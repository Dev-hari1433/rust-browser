//! What Servo calls back into: the pages, and the state they share with the backend.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use browser_core::external::{Navigation, classify};
use browser_core::{Security, TabId, TabIdAllocator};
use browser_ext::{Extensions, PageExtras};
use browser_net::download::file_name;
use browser_net::{BlockReason, ContentBlocker, Decision, PolicyEngine, RequestInfo, ResourceKind};
use content_security_policy::Destination;
use euclid::Scale;
use http::header::{CONTENT_DISPOSITION, CONTENT_TYPE, HeaderValue};
use http::{HeaderMap, StatusCode};
use net::browser_hooks;
use servo::accesskit::TreeUpdate;
use servo::user_contents::UserStyleSheet;
use servo::{
    AuthenticationRequest, ClipboardDelegate, ConsoleLogLevel, CreateNewWebViewRequest,
    EmbedderControl, EmbedderControlId, GeolocationDelegate, GeolocationWatchId, JSValue,
    LoadStatus, NavigationRequest, PermissionFeature, PermissionRequest, PositionRequest,
    PositionWatch, RenderingContext, Servo, ServoDelegate, ServoError, ServoUrl, StringRequest,
    UserAgentPlatform, UserContentManager, UserScript, WebResourceLoad, WebResourceResponse,
    WebView, WebViewBuilder, WebViewDelegate, WebViewId,
};
use url::Url;

use crate::accessibility::AccessibilityTree;
use crate::backend::{ConsoleLevel, EngineEvent, EventSink, LoadPhase, PageOptions};
use crate::prompts::{self, PendingPrompt, Permission, Prompt, PromptId, Waiting};
use crate::surface::Surface;
use crate::{pages, scripts};

/// Pages can open tabs without asking, so there has to be a limit somewhere.
const MAX_PAGES: usize = 32;
/// The width that pages for computers are laid out in, as in other mobile browsers.
const DESKTOP_WIDTH: f32 = 980.0;

/// Pages can write as much as they like, but nobody reads more of it.
const MAX_CONSOLE_MESSAGE: usize = 2_000;

/// One web page with everything that is particular to it.
pub(crate) struct Page {
    pub view: WebView,
    pub state: Rc<PageState>,
}

/// A document that takes the place of the one at an address.
pub(crate) enum Substitute {
    /// Our own design, which needs no changes.
    Reader(String),
    /// A copy of the page, which looks like the page.
    Saved(String),
}

/// What [`Extensions`] added to a page.
#[derive(Default)]
struct Extras {
    source: PageExtras,
    scripts: Vec<Rc<UserScript>>,
    styles: Vec<Rc<UserStyleSheet>>,
}

pub(crate) struct PageState {
    pub tab: TabId,
    pub options: Cell<PageOptions>,
    /// The document to show instead of the next one that is loaded.
    pub substitute: RefCell<Option<Substitute>>,
    pub accessibility: RefCell<AccessibilityTree>,
    content: UserContentManager,
    stylesheet: RefCell<Option<Rc<UserStyleSheet>>>,
    user_agent_script: RefCell<Option<Rc<UserScript>>>,
    extras: RefCell<Extras>,
    security: Cell<Security>,
    keyboard: Cell<Option<EmbedderControlId>>,
    /// Whether any document has arrived yet.
    pub shown: Cell<bool>,
}

impl PageState {
    fn new(tab: TabId, options: PageOptions, shared: &Shared) -> Rc<Self> {
        let content = UserContentManager::new(&shared.servo);
        let focus = scripts::FOCUS_BEFORE_OPENING.to_owned();
        content.add_script(Rc::new(UserScript::new(focus, None)));
        if shared.global_privacy_control {
            content.add_script(Rc::new(UserScript::new(scripts::PRIVACY_CONTROL.to_owned(), None)));
        }
        Rc::new(Self {
            tab,
            options: Cell::new(options),
            substitute: RefCell::default(),
            accessibility: RefCell::default(),
            content,
            stylesheet: RefCell::default(),
            user_agent_script: RefCell::default(),
            extras: RefCell::default(),
            security: Cell::default(),
            keyboard: Cell::default(),
            shown: Cell::default(),
        })
    }

    /// Hides ads on the page about to load at `url`.
    fn hide_ads(&self, blocker: &ContentBlocker, url: &Url) {
        let css = blocker.stylesheet(url);
        let mut current = self.stylesheet.borrow_mut();
        if current.as_ref().map(|sheet| sheet.source()) == css.as_ref() {
            return;
        }
        if let Some(old) = current.take() {
            self.content.remove_stylesheet(old);
        }
        let base = Url::parse("about:blank");
        if let (Some(css), Ok(base)) = (css, base) {
            let sheet = Rc::new(UserStyleSheet::new(css, base));
            self.content.add_stylesheet(sheet.clone());
            *current = Some(sheet);
        }
    }

    /// Adds what the user wants on the page about to load, instead of what was there.
    fn extend(&self, wanted: PageExtras) {
        if self.extras.borrow().source == wanted {
            return;
        }
        let old = self.extras.take();
        for script in old.scripts {
            self.content.remove_script(script);
        }
        for style in old.styles {
            self.content.remove_stylesheet(style);
        }
        let Ok(base) = Url::parse("about:blank") else { return };
        let mut new = Extras::default();
        for source in &wanted.scripts {
            let script = Rc::new(UserScript::new(source.clone(), None));
            self.content.add_script(script.clone());
            new.scripts.push(script);
        }
        for css in &wanted.styles {
            let style = Rc::new(UserStyleSheet::new(css.clone(), base.clone()));
            self.content.add_stylesheet(style.clone());
            new.styles.push(style);
        }
        new.source = wanted;
        self.extras.replace(new);
    }

    fn set_user_agent(&self, view: &WebView, desktop: bool) {
        let user_agent = desktop.then(|| {
            // Names the processor of the phone otherwise, by which some sites tell.
            UserAgentPlatform::Desktop.to_user_agent_string().replace("aarch64", "x86_64")
        });
        let mut current = self.user_agent_script.borrow_mut();
        if let Some(old) = current.take() {
            self.content.remove_script(old);
        }
        if let Some(user_agent) = &user_agent {
            let script = Rc::new(UserScript::new(scripts::user_agent(user_agent), None));
            self.content.add_script(script.clone());
            *current = Some(script);
        }
        browser_hooks::set_user_agent(view.id(), user_agent);
    }
}

/// What the network threads have to know or tell about the pages.
#[derive(Default)]
struct NetworkState {
    tabs: HashMap<WebViewId, TabId>,
    /// The page load that failed last in each tab, and whether the certificate was why.
    failures: HashMap<TabId, (String, bool)>,
}

#[derive(Clone, Default)]
struct Network(Arc<Mutex<NetworkState>>);

impl Network {
    fn lock(&self) -> MutexGuard<'_, NetworkState> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

struct NetworkObserver {
    network: Network,
    events: EventSink,
}

impl browser_hooks::Observer for NetworkObserver {
    fn download(&self, webview: WebViewId, url: &ServoUrl, headers: &HeaderMap) {
        let Some(tab) = self.network.lock().tabs.get(&webview).copied() else { return };
        let text = |name| headers.get(name).map(|value: &HeaderValue| value.as_bytes());
        let disposition = text(CONTENT_DISPOSITION).map(String::from_utf8_lossy);
        let mime = text(CONTENT_TYPE).map(|mime| {
            let mime = String::from_utf8_lossy(mime);
            mime.split(';').next().unwrap_or_default().trim().to_ascii_lowercase()
        });
        let url = url.clone().into_url();
        let file_name = file_name(disposition.as_deref(), &url, mime.as_deref());
        (self.events)(EngineEvent::DownloadRequested { tab, url, file_name, mime });
    }

    fn page_failed(&self, webview: WebViewId, url: &ServoUrl, certificate: bool) {
        let mut network = self.network.lock();
        if let Some(tab) = network.tabs.get(&webview).copied() {
            network.failures.insert(tab, (without_fragment(url.as_url()), certificate));
        }
    }
}

fn without_fragment(url: &Url) -> String {
    let mut url = url.clone();
    url.set_fragment(None);
    url.into()
}

/// State shared between the backend and the delegates Servo calls back into.
///
/// Servo runs delegates while `spin_event_loop` is on the stack, so no borrow of
/// `pages`, `prompts` or `surface` may be held across a call into Servo.
pub(crate) struct Shared {
    pub servo: Servo,
    pub pages: RefCell<HashMap<TabId, Page>>,
    pub active: Cell<Option<TabId>>,
    pub surface: RefCell<Option<Surface>>,
    pub density: Cell<f32>,
    /// The active page has produced a frame that is not on screen yet.
    pub frame_due: Cell<bool>,
    /// Scripts to run after Servo's event loop, which cannot start one while it hands
    /// over the result of another.
    pub scripts_due: RefCell<Vec<(WebView, String)>>,
    pub dark: Cell<bool>,
    pub policy: Arc<PolicyEngine>,
    events: EventSink,
    blocker: ContentBlocker,
    extensions: Extensions,
    pub reports_console: Cell<bool>,
    global_privacy_control: bool,
    tab_ids: TabIdAllocator,
    network: Network,
    prompts: RefCell<HashMap<PromptId, PendingPrompt>>,
    next_prompt: Cell<PromptId>,
    position: RefCell<PositionUsers>,
}

/// The pages waiting for the position of the device.
#[derive(Default)]
struct PositionUsers {
    requests: Vec<(TabId, PositionRequest)>,
    watches: Vec<(TabId, PositionWatch)>,
}

impl PositionUsers {
    fn is_empty(&self) -> bool {
        self.requests.is_empty() && self.watches.is_empty()
    }
}

pub(crate) struct SharedOptions {
    pub events: EventSink,
    pub policy: Arc<PolicyEngine>,
    pub blocker: ContentBlocker,
    pub extensions: Extensions,
    pub global_privacy_control: bool,
    pub tab_ids: TabIdAllocator,
}

impl Shared {
    pub fn new(servo: Servo, options: SharedOptions) -> Rc<Self> {
        let network = Network::default();
        browser_hooks::set_observer(Arc::new(NetworkObserver {
            network: network.clone(),
            events: options.events.clone(),
        }));
        let shared = Rc::new(Self {
            servo,
            pages: RefCell::default(),
            active: Cell::default(),
            surface: RefCell::default(),
            density: Cell::new(1.0),
            frame_due: Cell::default(),
            scripts_due: RefCell::default(),
            dark: Cell::default(),
            policy: options.policy,
            events: options.events,
            blocker: options.blocker,
            extensions: options.extensions,
            reports_console: Cell::default(),
            global_privacy_control: options.global_privacy_control,
            tab_ids: options.tab_ids,
            network,
            prompts: RefCell::default(),
            next_prompt: Cell::new(1),
            position: RefCell::default(),
        });
        shared.servo.set_delegate(Rc::new(GlobalDelegate(shared.clone())));
        shared
    }

    pub fn emit(&self, event: EngineEvent) {
        (self.events)(event);
    }

    pub fn page(&self, tab: TabId) -> Option<(WebView, Rc<PageState>)> {
        self.pages.borrow().get(&tab).map(|page| (page.view.clone(), page.state.clone()))
    }

    pub fn active_page(&self) -> Option<(WebView, Rc<PageState>)> {
        self.page(self.active.get()?)
    }

    pub fn all_views(&self) -> Vec<(TabId, WebView)> {
        self.pages.borrow().iter().map(|(tab, page)| (*tab, page.view.clone())).collect()
    }

    pub fn rendering_context(&self) -> Option<Rc<dyn RenderingContext>> {
        self.surface.borrow().as_ref().map(Surface::rendering_context)
    }

    pub fn scale<T, U>(&self) -> Scale<f32, T, U> {
        Scale::new(self.density.get())
    }

    /// Creates the page of `tab`. `builder` comes with everything but what is set here.
    pub fn create_page(self: &Rc<Self>, tab: TabId, options: PageOptions, builder: WebViewBuilder) {
        let state = PageState::new(tab, options, self);
        let delegate = Rc::new(PageDelegate { shared: self.clone(), state: state.clone() });
        let view = builder
            .hidpi_scale_factor(self.scale())
            .user_content_manager(Rc::new(state.content.clone()))
            .clipboard_delegate(delegate.clone())
            .geolocation_delegate(delegate.clone())
            .delegate(delegate)
            .build();
        self.network.lock().tabs.insert(view.id(), tab);
        view.notify_theme_change(self.theme());
        self.pages.borrow_mut().insert(tab, Page { view: view.clone(), state: state.clone() });
        self.apply_options(&view, &state, options);
    }

    pub fn theme(&self) -> servo::Theme {
        if self.dark.get() { servo::Theme::Dark } else { servo::Theme::Light }
    }

    pub fn apply_options(&self, view: &WebView, state: &PageState, options: PageOptions) {
        let old = state.options.replace(options);
        if old.desktop != options.desktop
            || options.desktop != state.user_agent_script.borrow().is_some()
        {
            state.set_user_agent(view, options.desktop);
        }
        self.apply_zoom(view, state);
    }

    pub fn apply_zoom(&self, view: &WebView, state: &PageState) {
        let options = state.options.get();
        let zoom = if options.zoom.is_finite() { options.zoom.clamp(0.25, 5.0) } else { 1.0 };
        let width = self.rendering_context().map_or(0.0, |context| context.size2d().width as f32);
        let fit = width / self.density.get() / DESKTOP_WIDTH;
        let zoom = if options.desktop && fit > 0.0 { zoom * fit.min(1.0) } else { zoom };
        if (view.page_zoom() - zoom).abs() > 0.001 {
            view.set_page_zoom(zoom);
        }
    }

    pub fn close_page(&self, tab: TabId) {
        self.dismiss_prompts(tab);
        let users = &self.position;
        let (requests, watches): (Vec<_>, Vec<_>) = {
            let mut users = users.borrow_mut();
            let of_tab = |owner: TabId| owner == tab;
            (
                users.requests.extract_if(.., |(owner, _)| of_tab(*owner)).collect(),
                users.watches.extract_if(.., |(owner, _)| of_tab(*owner)).collect(),
            )
        };
        if !(requests.is_empty() && watches.is_empty()) && users.borrow().is_empty() {
            self.emit(EngineEvent::PositionNotWanted);
        }
        // Bound first: dropping a page calls into Servo, which must not happen while
        // `pages` is borrowed.
        let page = self.pages.borrow_mut().remove(&tab);
        if let Some(page) = &page {
            browser_hooks::set_user_agent(page.view.id(), None);
            let mut network = self.network.lock();
            network.tabs.remove(&page.view.id());
            network.failures.remove(&tab);
        }
        drop(page);
    }

    /// Shows a prompt, or answers it with its default if the user is elsewhere: they
    /// could not tell which page is asking.
    fn ask(
        &self,
        tab: TabId,
        control: Option<EmbedderControlId>,
        prompt: Prompt,
        waiting: Waiting,
    ) {
        if self.active.get() != Some(tab) {
            return;
        }
        let id = self.store(PendingPrompt { tab, control, waiting });
        self.emit(EngineEvent::Prompt { tab, id, prompt });
    }

    fn store(&self, prompt: PendingPrompt) -> PromptId {
        let id = self.next_prompt.get();
        self.next_prompt.set(id + 1);
        self.prompts.borrow_mut().insert(id, prompt);
        id
    }

    pub fn answer_prompt(&self, id: PromptId, answer: prompts::PromptAnswer) {
        let Some(prompt) = self.prompts.borrow_mut().remove(&id) else { return };
        let tab = prompt.tab;
        if let Some(request) = prompt.waiting.answer(answer) {
            let waiting = Waiting::ClipboardText(request);
            let id = self.store(PendingPrompt { tab, control: None, waiting });
            self.emit(EngineEvent::ClipboardWanted { id });
        }
    }

    pub fn dismiss_prompts(&self, tab: TabId) {
        self.withdraw(|prompt| prompt.tab == tab);
    }

    fn withdraw(&self, matches: impl Fn(&PendingPrompt) -> bool) {
        let gone: Vec<_> =
            self.prompts.borrow_mut().extract_if(|_, prompt| matches(prompt)).collect();
        for (id, _) in &gone {
            self.emit(EngineEvent::PromptDismissed { id: *id });
        }
    }

    pub fn provide_position(&self, position: servo::GeolocationResult) {
        let requests = std::mem::take(&mut self.position.borrow_mut().requests);
        for (_, request) in requests {
            match position.clone() {
                Ok(position) => request.success(position),
                Err(error) => request.failure(error),
            }
        }
        for (_, watch) in &self.position.borrow().watches {
            match position.clone() {
                Ok(position) => watch.update(position),
                Err(error) => watch.error(error),
            }
        }
        if self.position.borrow().is_empty() {
            self.emit(EngineEvent::PositionNotWanted);
        }
    }

    /// Applies the request policy to a load Servo is about to perform.
    fn filter(&self, page: Option<(&WebView, &PageState)>, load: WebResourceLoad) {
        let request = load.request();
        let url = request.url.clone().into_url();
        let tab = page.map(|(_, state)| state.tab);
        let is_page = request.is_for_main_frame && request.destination == Destination::Document;
        let shown = page.and_then(|(view, _)| view.url()).filter(|_| !is_page);
        let info = RequestInfo {
            kind: resource_kind(request.destination),
            method: request.method.to_string(),
            // The referrer names the actual requester, even inside frames, but
            // pages can withhold it.
            initiator: request
                .referrer_url
                .clone()
                .map(|url| url.into_url())
                .or_else(|| page.and_then(|(view, _)| view.url())),
            page: shown,
            is_redirect: request.is_redirect,
            // Requests without a page could belong to a private one.
            private: page.is_none_or(|(_, state)| state.options.get().private),
            url: url.clone(),
        };
        if let Some((_, state)) = page.filter(|_| is_page) {
            self.network.lock().failures.remove(&state.tab);
            let substitute = state.substitute.take();
            state.extend(match &substitute {
                Some(Substitute::Reader(_)) => PageExtras::default(),
                // The copy runs no scripts of its own, and gets none either.
                Some(Substitute::Saved(_)) => {
                    PageExtras { scripts: Vec::new(), ..self.extensions.for_page(&url) }
                }
                None => self.extensions.for_page(&url),
            });
            if let Some(Substitute::Reader(html) | Substitute::Saved(html)) = substitute {
                return respond(load, StatusCode::OK, HTML, html.into_bytes());
            }
            state.hide_ads(&self.blocker, &url);
        }
        if let Some(tab) = tab.filter(|_| info.kind != ResourceKind::Document) {
            self.emit(EngineEvent::ResourceRequested { tab });
        }

        let shows_document = matches!(info.kind, ResourceKind::Document | ResourceKind::Frame);
        let reason = match self.policy.decide(&info) {
            // Dropping the load lets it continue unchanged.
            Decision::Allow => return,
            Decision::Respond { content_type, body } => {
                return respond(load, StatusCode::OK, &content_type, body.into_owned());
            }
            Decision::Clean(target) => {
                let page = pages::redirect(&target);
                return respond(load, StatusCode::OK, HTML, page.into_bytes());
            }
            Decision::Upgrade(target) if shows_document && info.method == "GET" => {
                let page = pages::redirect(&target);
                return respond(load, StatusCode::OK, HTML, page.into_bytes());
            }
            // Resending a form, or a mixed-content subresource, is not worth the
            // risk of doing it insecurely.
            Decision::Upgrade(_) => BlockReason::Insecure,
            Decision::Block(reason) => reason,
        };
        let is_ad = matches!(reason, BlockReason::Filter(_) | BlockReason::BlockedHost(_));
        let reason = reason.to_string();

        if info.kind == ResourceKind::Document {
            let page = pages::blocked(&url, &reason);
            respond(load, StatusCode::FORBIDDEN, HTML, page.into_bytes());
        } else if shows_document {
            // Most likely an advertisement; nothing should be left of it.
            respond(load, StatusCode::OK, HTML, Vec::new());
        } else {
            load.intercept(WebResourceResponse::new(url.clone())).cancel();
        }
        self.emit(EngineEvent::RequestBlocked { tab, url, reason, is_ad });
    }
}

const HTML: &str = "text/html; charset=utf-8";

fn respond(load: WebResourceLoad, status: StatusCode, content_type: &str, body: Vec<u8>) {
    let mut headers = HeaderMap::new();
    if let Ok(value) = HeaderValue::from_str(content_type) {
        headers.insert(CONTENT_TYPE, value);
    }
    let url = load.request().url.clone().into_url();
    let response = WebResourceResponse::new(url).headers(headers).status_code(status);
    let mut intercepted = load.intercept(response);
    intercepted.send_body_data(body);
    intercepted.finish();
}

fn resource_kind(destination: Destination) -> ResourceKind {
    match destination {
        Destination::Document => ResourceKind::Document,
        Destination::Frame | Destination::IFrame | Destination::Embed | Destination::Object => {
            ResourceKind::Frame
        }
        Destination::Script | Destination::Json | Destination::Xslt => ResourceKind::Script,
        Destination::Style => ResourceKind::Style,
        Destination::Image => ResourceKind::Image,
        Destination::Font => ResourceKind::Font,
        Destination::Audio | Destination::Video | Destination::Track => ResourceKind::Media,
        Destination::None => ResourceKind::Fetch,
        Destination::Worker
        | Destination::ServiceWorker
        | Destination::SharedWorker
        | Destination::AudioWorklet
        | Destination::PaintWorklet => ResourceKind::Worker,
        _ => ResourceKind::Other,
    }
}

/// Requests that do not belong to a page, such as those of service workers.
struct GlobalDelegate(Rc<Shared>);

impl ServoDelegate for GlobalDelegate {
    fn notify_error(&self, error: ServoError) {
        tracing::error!(?error, "Servo reported an error");
    }

    fn load_web_resource(&self, load: WebResourceLoad) {
        self.0.filter(None, load);
    }
}

struct PageDelegate {
    shared: Rc<Shared>,
    state: Rc<PageState>,
}

impl PageDelegate {
    fn emit(&self, event: EngineEvent) {
        self.shared.emit(event);
    }

    fn is_active(&self) -> bool {
        self.shared.active.get() == Some(self.state.tab)
    }

    fn security_of(&self, url: &Url) -> Security {
        let tab = self.state.tab;
        let failure = self.shared.network.lock().failures.get(&tab).cloned();
        let failure = failure.filter(|(failed, _)| *failed == without_fragment(url));
        let host = url.host_str().unwrap_or_default();
        match (failure, url.scheme()) {
            (Some((_, true)), _) => Security::CertificateError,
            (Some((_, false)), _) => Security::None,
            (None, "http") => Security::Insecure,
            (None, "https") => {
                let private = self.state.options.get().private;
                if browser_hooks::has_certificate_override(host, private) {
                    Security::CertificateBypassed
                } else {
                    Security::Secure
                }
            }
            _ => Security::None,
        }
    }

    fn update_security(&self, url: &Url) {
        let security = self.security_of(url);
        if self.state.security.replace(security) != security {
            self.emit(EngineEvent::SecurityChanged { tab: self.state.tab, security });
        }
    }

    /// Asks the page itself for its address and title. Servo reports that a page is complete and
    /// that the address changed from different threads, so either can come first, and
    /// `WebView::url` may still be that of the page before.
    fn report_visit(&self, view: &WebView) {
        let page = Self { shared: self.shared.clone(), state: self.state.clone() };
        view.evaluate_javascript("[location.href, document.title]", move |answer| {
            let Ok(JSValue::Array(answer)) = answer else { return };
            let mut answer = answer.into_iter();
            let Some(JSValue::String(address)) = answer.next() else { return };
            let title = match answer.next() {
                Some(JSValue::String(title)) => Some(title),
                _ => None,
            };
            let Ok(url) = Url::parse(&address) else { return };
            // Error messages are not pages that anyone wants to go back to.
            if page.security_of(&url).is_page() {
                page.emit(EngineEvent::Visited { tab: page.state.tab, url, title });
            }
        });
    }

    /// Applies the rules that go by the classes and ids of the page.
    fn hide_named_ads(&self, view: &WebView) {
        let Some(url) = view.url().filter(|url| self.shared.blocker.protects(url)) else { return };
        let (due_in, shared) = (view.clone(), self.shared.clone());
        view.evaluate_javascript(scripts::names(), move |names| {
            let Ok(JSValue::String(names)) = names else { return };
            let Ok((classes, ids)) = serde_json::from_str::<(Vec<String>, Vec<String>)>(&names)
            else {
                return;
            };
            let selectors = shared.blocker.generic_selectors(&url, &classes, &ids);
            if !selectors.is_empty() {
                shared.scripts_due.borrow_mut().push((due_in, scripts::hide(&selectors)));
            }
        });
    }
}

impl WebViewDelegate for PageDelegate {
    fn notify_new_frame_ready(&self, _: WebView) {
        if self.is_active() {
            self.shared.frame_due.set(true);
        }
    }

    fn notify_load_status_changed(&self, view: WebView, status: LoadStatus) {
        let phase = match status {
            LoadStatus::Started => LoadPhase::Started,
            LoadStatus::HeadParsed => LoadPhase::HeadParsed,
            LoadStatus::Complete => LoadPhase::Finished,
            LoadStatus::Stopped => LoadPhase::Stopped,
        };
        if status == LoadStatus::HeadParsed {
            self.state.shown.set(true);
        }
        if status == LoadStatus::Started {
            self.shared.dismiss_prompts(self.state.tab);
            // Not known again, as the session assumes too.
            self.state.security.set(Security::None);
        } else if let Some(url) = view.url() {
            self.update_security(&url);
        }
        if status == LoadStatus::Complete {
            self.hide_named_ads(&view);
        }
        self.emit(EngineEvent::Load { tab: self.state.tab, phase });
        if status == LoadStatus::Complete {
            self.report_visit(&view);
        }
    }

    fn notify_url_changed(&self, _: WebView, url: Url) {
        self.update_security(&url);
        self.emit(EngineEvent::UrlChanged { tab: self.state.tab, url });
    }

    fn notify_page_title_changed(&self, _: WebView, title: Option<String>) {
        self.emit(EngineEvent::TitleChanged { tab: self.state.tab, title });
    }

    fn notify_history_changed(&self, _: WebView, urls: Vec<Url>, current: usize) {
        self.emit(EngineEvent::HistoryChanged { tab: self.state.tab, urls, current });
    }

    fn notify_crashed(&self, _: WebView, reason: String, backtrace: Option<String>) {
        let tab = self.state.tab;
        tracing::error!(%tab, reason, backtrace, "page crashed");
        self.shared.dismiss_prompts(tab);
        self.emit(EngineEvent::PageCrashed { tab, reason });
    }

    fn notify_closed(&self, _: WebView) {
        self.emit(EngineEvent::CloseRequested { tab: self.state.tab });
    }

    fn show_console_message(&self, _: WebView, level: ConsoleLogLevel, message: String) {
        if !self.shared.reports_console.get() || self.state.options.get().private {
            return;
        }
        let level = match level {
            ConsoleLogLevel::Debug | ConsoleLogLevel::Trace => ConsoleLevel::Debug,
            ConsoleLogLevel::Warn => ConsoleLevel::Warning,
            ConsoleLogLevel::Error => ConsoleLevel::Error,
            ConsoleLogLevel::Log
            | ConsoleLogLevel::Info
            | ConsoleLogLevel::Dir
            | ConsoleLogLevel::Table => ConsoleLevel::Info,
        };
        let message = message.chars().take(MAX_CONSOLE_MESSAGE).collect();
        self.emit(EngineEvent::Console { tab: self.state.tab, level, message });
    }

    fn request_navigation(&self, _: WebView, request: NavigationRequest) {
        // Pages must not reach `file:` (the app's private data) or engine-internal
        // schemes.
        match classify(&request.url) {
            Navigation::Web => request.allow(),
            Navigation::External(link) => {
                request.deny();
                if self.is_active() {
                    self.emit(EngineEvent::ExternalLink { tab: self.state.tab, link });
                }
            }
            Navigation::Refused => {
                tracing::info!(scheme = request.url.scheme(), "refused to navigate");
                request.deny();
            }
        }
    }

    fn request_create_new(&self, _: WebView, request: CreateNewWebViewRequest) {
        let shared = &self.shared;
        let too_many = shared.pages.borrow().len() >= MAX_PAGES;
        // A page the user cannot see has no business opening others.
        if too_many || !self.is_active() {
            return;
        }
        let Some(context) = shared.rendering_context() else {
            return;
        };
        let tab = shared.tab_ids.next_id();
        shared.create_page(tab, self.state.options.get(), request.builder(context));
        shared.emit(EngineEvent::PopupOpened { tab, opener: self.state.tab });
    }

    fn load_web_resource(&self, view: WebView, load: WebResourceLoad) {
        self.shared.filter(Some((&view, &self.state)), load);
    }

    fn request_permission(&self, _: WebView, request: PermissionRequest) {
        let permission = match request.feature() {
            PermissionFeature::Geolocation => Permission::Geolocation,
            PermissionFeature::Camera => Permission::Camera,
            PermissionFeature::Microphone => Permission::Microphone,
            // Nothing the browser could offer, so there is no point in asking.
            _ => return request.deny(),
        };
        let prompt = Prompt::Permission(permission);
        self.shared.ask(self.state.tab, None, prompt, Waiting::Permission(request));
    }

    fn request_authentication(&self, _: WebView, request: AuthenticationRequest) {
        // The proxy is our own, and its password is in its address.
        if !request.for_proxy() {
            let host = request.url().host_str().unwrap_or_default().to_owned();
            let prompt = Prompt::SignIn { host };
            self.shared.ask(self.state.tab, None, prompt, Waiting::SignIn(request));
        }
    }

    fn show_embedder_control(&self, _: WebView, control: EmbedderControl) {
        let id = control.id();
        // Controls that are not handled answer with their default when dropped.
        let (prompt, waiting) = match control {
            EmbedderControl::InputMethod(input) => {
                if input.allow_virtual_keyboard() {
                    self.state.keyboard.set(Some(input.id()));
                    let multiline = input.multiline();
                    self.emit(EngineEvent::KeyboardRequested { tab: self.state.tab, multiline });
                }
                return;
            }
            EmbedderControl::SimpleDialog(dialog) => {
                (prompts::dialog(&dialog), Waiting::Dialog(dialog))
            }
            EmbedderControl::SelectElement(select) => {
                (prompts::select(&select), Waiting::Select(select))
            }
            EmbedderControl::FilePicker(picker) if !picker.select_directory() => {
                (prompts::file(&picker), Waiting::File(picker))
            }
            EmbedderControl::ContextMenu(menu) => match prompts::context_menu(&menu) {
                Some(prompt) => (prompt, Waiting::Menu(menu)),
                None => return,
            },
            _ => return,
        };
        self.shared.ask(self.state.tab, Some(id), prompt, waiting);
    }

    fn hide_embedder_control(&self, _: WebView, control: EmbedderControlId) {
        if self.state.keyboard.get() == Some(control) {
            self.state.keyboard.set(None);
            self.emit(EngineEvent::KeyboardDismissed { tab: self.state.tab });
        } else {
            self.shared.withdraw(|prompt| prompt.control == Some(control));
        }
    }

    fn notify_accessibility_tree_update(&self, view: WebView, update: TreeUpdate) {
        self.state.accessibility.borrow_mut().update(view.accesskit_tree_id(), update);
    }
}

impl ClipboardDelegate for PageDelegate {
    fn clear(&self, _: WebView) {
        // No good reason for a page to delete what the user copied.
    }

    fn get_text(&self, _: WebView, request: StringRequest) {
        // Pasting is done by the app, so only scripts end up here.
        let prompt = Prompt::Permission(Permission::Clipboard);
        self.shared.ask(self.state.tab, None, prompt, Waiting::ClipboardPermission(request));
    }

    fn set_text(&self, _: WebView, text: String) {
        if self.is_active() {
            self.emit(EngineEvent::ClipboardWrite(text));
        }
    }
}

impl GeolocationDelegate for PageDelegate {
    fn request_position(&self, _: WebView, request: PositionRequest) {
        let high_accuracy = request.options().high_accuracy;
        self.shared.position.borrow_mut().requests.push((self.state.tab, request));
        self.emit(EngineEvent::PositionWanted { high_accuracy });
    }

    fn start_watch(&self, _: WebView, watch: PositionWatch) {
        let high_accuracy = watch.options().high_accuracy;
        self.shared.position.borrow_mut().watches.push((self.state.tab, watch));
        self.emit(EngineEvent::PositionWanted { high_accuracy });
    }

    fn stop_watch(&self, _: WebView, id: &GeolocationWatchId) {
        let mut users = self.shared.position.borrow_mut();
        users.watches.retain(|(_, watch)| watch.id() != *id);
        let empty = users.is_empty();
        drop(users);
        if empty {
            self.emit(EngineEvent::PositionNotWanted);
        }
    }
}
