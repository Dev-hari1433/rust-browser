//! [`RenderBackend`] implemented with Servo.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use browser_core::{TabId, TabIdAllocator};
use browser_net::{BlockReason, Decision, PolicyEngine, RequestInfo, ResourceKind};
use content_security_policy::Destination;
use dpi::PhysicalSize;
use euclid::Scale;
use http::header::{CONTENT_TYPE, HeaderValue};
use http::{HeaderMap, StatusCode};
use servo::{
    CreateNewWebViewRequest, DeviceIntRect, DevicePoint, EmbedderControl, EmbedderControlId,
    ImeEvent, InputEvent, JSValue, Key, KeyState, KeyboardEvent, LoadStatus, NamedKey,
    NavigationRequest, Opts, Preferences, RenderingContext, Servo, ServoBuilder, ServoDelegate,
    ServoError, StorageType, TouchEvent, TouchEventType, TouchId, TouchPointerType,
    UserContentManager, UserScript, WebResourceLoad, WebResourceResponse, WebView, WebViewBuilder,
    WebViewDelegate,
};
use url::Url;

use crate::backend::{
    EditKey, EngineCommand, EngineError, EngineEvent, EngineOptions, EventSink, LoadPhase,
    RenderBackend, TouchPhase,
};
use crate::pages;
use crate::surface::{Surface, SurfaceTarget};
use crate::waker::EngineWaker;

/// Pages can open tabs without asking, so there has to be a limit somewhere.
const MAX_PAGES: usize = 32;

const PRIVACY_CONTROL_SCRIPT: &str = "Object.defineProperty(Navigator.prototype, \
     'globalPrivacyControl', { get: () => true, configurable: true, enumerable: true });";

/// State shared between the backend and the delegates Servo calls back into.
///
/// Servo runs delegates while `spin_event_loop` is on the stack, so no borrow of
/// `pages` or `surface` may be held across a call into Servo.
struct Shared {
    events: EventSink,
    policy: Arc<PolicyEngine>,
    tab_ids: TabIdAllocator,
    pages: RefCell<HashMap<TabId, WebView>>,
    active: Cell<Option<TabId>>,
    surface: RefCell<Option<Surface>>,
    density: Cell<f32>,
    /// The active page has produced a frame that is not on screen yet.
    frame_due: Cell<bool>,
    user_content: Rc<UserContentManager>,
}

impl Shared {
    fn emit(&self, event: EngineEvent) {
        (self.events)(event);
    }

    fn page(&self, tab: TabId) -> Option<WebView> {
        self.pages.borrow().get(&tab).cloned()
    }

    fn active_page(&self) -> Option<WebView> {
        self.page(self.active.get()?)
    }

    fn rendering_context(&self) -> Option<Rc<dyn RenderingContext>> {
        self.surface.borrow().as_ref().map(Surface::rendering_context)
    }

    fn scale<T, U>(&self) -> Scale<f32, T, U> {
        Scale::new(self.density.get())
    }

    /// Applies the request policy to a load Servo is about to perform.
    fn filter(&self, tab: Option<TabId>, page: Option<Url>, load: WebResourceLoad) {
        let request = load.request();
        let url = request.url.clone().into_url();
        let info = RequestInfo {
            kind: resource_kind(request.destination),
            method: request.method.to_string(),
            // The referrer names the actual requester, even inside frames, but
            // pages can withhold it.
            initiator: request.referrer_url.clone().map(|url| url.into_url()).or(page),
            is_redirect: request.is_redirect,
            url: url.clone(),
        };
        if let Some(tab) = tab.filter(|_| info.kind != ResourceKind::Document) {
            self.emit(EngineEvent::ResourceRequested { tab });
        }

        let shows_document = matches!(info.kind, ResourceKind::Document | ResourceKind::Frame);
        let reason = match self.policy.decide(&info) {
            // Dropping the load lets it continue unchanged.
            Decision::Allow => return,
            Decision::Respond { content_type, body } => {
                return respond(load, StatusCode::OK, &content_type, body.into_owned());
            },
            Decision::Upgrade(target) if shows_document && info.method == "GET" => {
                let page = pages::redirect(&target);
                return respond(load, StatusCode::OK, HTML, page.into_bytes());
            },
            // Resending a form, or a mixed-content subresource, is not worth the
            // risk of doing it insecurely.
            Decision::Upgrade(_) => BlockReason::Insecure,
            Decision::Block(reason) => reason,
        }
        .to_string();

        if shows_document {
            let page = pages::blocked(&url, &reason);
            respond(load, StatusCode::FORBIDDEN, HTML, page.into_bytes());
        } else {
            load.intercept(WebResourceResponse::new(url.clone())).cancel();
        }
        self.emit(EngineEvent::RequestBlocked { tab, url, reason });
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
        Destination::Frame |
        Destination::IFrame |
        Destination::Embed |
        Destination::Object => ResourceKind::Frame,
        Destination::Script | Destination::Json | Destination::Xslt => ResourceKind::Script,
        Destination::Style => ResourceKind::Style,
        Destination::Image => ResourceKind::Image,
        Destination::Font => ResourceKind::Font,
        Destination::Audio | Destination::Video | Destination::Track => ResourceKind::Media,
        Destination::None => ResourceKind::Fetch,
        Destination::Worker |
        Destination::ServiceWorker |
        Destination::SharedWorker |
        Destination::AudioWorklet |
        Destination::PaintWorklet => ResourceKind::Worker,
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
        self.0.filter(None, None, load);
    }
}

struct PageDelegate {
    tab: TabId,
    shared: Rc<Shared>,
    keyboard: Cell<Option<EmbedderControlId>>,
}

impl PageDelegate {
    fn new(tab: TabId, shared: &Rc<Shared>) -> Rc<Self> {
        Rc::new(Self { tab, shared: shared.clone(), keyboard: Cell::new(None) })
    }
}

impl WebViewDelegate for PageDelegate {
    fn notify_new_frame_ready(&self, _: WebView) {
        if self.shared.active.get() == Some(self.tab) {
            self.shared.frame_due.set(true);
        }
    }

    fn notify_load_status_changed(&self, _: WebView, status: LoadStatus) {
        let phase = match status {
            LoadStatus::Started => LoadPhase::Started,
            LoadStatus::HeadParsed => LoadPhase::HeadParsed,
            LoadStatus::Complete => LoadPhase::Finished,
            LoadStatus::Stopped => LoadPhase::Stopped,
        };
        self.shared.emit(EngineEvent::Load { tab: self.tab, phase });
    }

    fn notify_url_changed(&self, _: WebView, url: Url) {
        self.shared.emit(EngineEvent::UrlChanged { tab: self.tab, url });
    }

    fn notify_page_title_changed(&self, _: WebView, title: Option<String>) {
        self.shared.emit(EngineEvent::TitleChanged { tab: self.tab, title });
    }

    fn notify_history_changed(&self, _: WebView, urls: Vec<Url>, current: usize) {
        self.shared.emit(EngineEvent::HistoryChanged { tab: self.tab, urls, current });
    }

    fn notify_crashed(&self, _: WebView, reason: String, backtrace: Option<String>) {
        tracing::error!(tab = %self.tab, reason, backtrace, "page crashed");
        self.shared.emit(EngineEvent::PageCrashed { tab: self.tab, reason });
    }

    fn notify_closed(&self, _: WebView) {
        self.shared.emit(EngineEvent::CloseRequested { tab: self.tab });
    }

    fn request_navigation(&self, _: WebView, request: NavigationRequest) {
        // Pages must not reach `file:` (the app's private data) or engine-internal
        // schemes. App links such as `intent:` and `tel:` are Phase 2.
        match request.url.scheme() {
            "http" | "https" | "about" | "data" | "blob" | "javascript" => request.allow(),
            scheme => {
                tracing::info!(scheme, "refused to navigate to an unsupported scheme");
                request.deny();
            },
        }
    }

    fn request_create_new(&self, _: WebView, request: CreateNewWebViewRequest) {
        let shared = &self.shared;
        let too_many = shared.pages.borrow().len() >= MAX_PAGES;
        // A page the user cannot see has no business opening others.
        if too_many || shared.active.get() != Some(self.tab) {
            return;
        }
        let Some(context) = shared.rendering_context() else {
            return;
        };
        let tab = shared.tab_ids.next_id();
        let page = request
            .builder(context)
            .hidpi_scale_factor(shared.scale())
            .user_content_manager(shared.user_content.clone())
            .delegate(PageDelegate::new(tab, shared))
            .build();
        shared.pages.borrow_mut().insert(tab, page);
        shared.emit(EngineEvent::PopupOpened { tab, opener: self.tab });
    }

    fn load_web_resource(&self, webview: WebView, load: WebResourceLoad) {
        self.shared.filter(Some(self.tab), webview.url(), load);
    }

    fn show_embedder_control(&self, _: WebView, control: EmbedderControl) {
        // Other controls (menus, pickers, dialogs) answer with their default
        // response when dropped, so pages never hang waiting for one.
        if let EmbedderControl::InputMethod(input) = control &&
            input.allow_virtual_keyboard()
        {
            self.keyboard.set(Some(input.id()));
            self.shared.emit(EngineEvent::KeyboardRequested {
                tab: self.tab,
                multiline: input.multiline(),
            });
        }
    }

    fn hide_embedder_control(&self, _: WebView, control: EmbedderControlId) {
        if self.keyboard.get() == Some(control) {
            self.keyboard.set(None);
            self.shared.emit(EngineEvent::KeyboardDismissed { tab: self.tab });
        }
    }
}

pub struct ServoBackend {
    // Declared before `servo` so that pages and the GL context are dropped first.
    shared: Rc<Shared>,
    /// Loads requested before there was a surface to create a page with.
    waiting: HashMap<TabId, Url>,
    visible: bool,
    servo: Servo,
}

impl ServoBackend {
    pub fn new(options: EngineOptions, waker: EngineWaker, events: EventSink) -> Self {
        let mut preferences = Preferences::default();
        preferences.viewport_meta_enabled = true;

        let servo = ServoBuilder::default()
            .opts(Opts { config_dir: Some(options.data_dir), ..Default::default() })
            .preferences(preferences)
            .event_loop_waker(Box::new(waker))
            .build();

        let user_content = Rc::new(UserContentManager::new(&servo));
        if options.global_privacy_control {
            let script = UserScript::new(PRIVACY_CONTROL_SCRIPT.to_owned(), None);
            user_content.add_script(Rc::new(script));
        }

        let shared = Rc::new(Shared {
            events,
            policy: options.policy,
            tab_ids: options.tab_ids,
            pages: RefCell::default(),
            active: Cell::new(None),
            surface: RefCell::new(None),
            density: Cell::new(1.0),
            frame_due: Cell::new(false),
            user_content,
        });
        servo.set_delegate(Rc::new(GlobalDelegate(shared.clone())));
        Self { shared, waiting: HashMap::new(), visible: true, servo }
    }

    fn require_page(&self, tab: TabId) -> Result<WebView, EngineError> {
        self.shared.page(tab).ok_or(EngineError::NoPage(tab))
    }

    fn attach(&mut self, target: SurfaceTarget, density: f32) -> Result<(), EngineError> {
        let size = target.size();
        let density = if density.is_finite() && density > 0.0 { density } else { 1.0 };
        self.shared.density.set(density);
        let mut surface = self.shared.surface.borrow_mut();
        match surface.as_mut() {
            Some(surface) => surface.attach(target)?,
            None => *surface = Some(Surface::new(target)?),
        }
        drop(surface);

        for page in self.all_pages() {
            page.set_hidpi_scale_factor(self.shared.scale());
        }
        self.resize(size);
        for (tab, url) in std::mem::take(&mut self.waiting) {
            self.load(tab, url)?;
        }
        Ok(())
    }

    fn resize(&self, size: PhysicalSize<u32>) {
        // Resizing one page resizes the context, and through it all others.
        if let Some(page) = self.shared.active_page().or_else(|| self.all_pages().pop()) {
            page.resize(size);
        } else if let Some(context) = self.shared.rendering_context() {
            context.resize(size);
        }
        // A new or resized window starts out empty.
        self.shared.frame_due.set(true);
    }

    fn all_pages(&self) -> Vec<WebView> {
        self.shared.pages.borrow().values().cloned().collect()
    }

    fn load(&mut self, tab: TabId, url: Url) -> Result<(), EngineError> {
        // Upgrading here avoids a visible detour through the insecure address.
        let url = match self.shared.policy.evaluate(&RequestInfo::document(url.clone())) {
            Decision::Upgrade(upgraded) => upgraded,
            _ => url,
        };
        if let Some(page) = self.shared.page(tab) {
            page.load(url);
            return Ok(());
        }
        let Some(context) = self.shared.rendering_context() else {
            self.waiting.insert(tab, url);
            return Ok(());
        };
        let page = WebViewBuilder::new(&self.servo, context)
            .url(url)
            .hidpi_scale_factor(self.shared.scale())
            .user_content_manager(self.shared.user_content.clone())
            .delegate(PageDelegate::new(tab, &self.shared))
            .build();
        self.shared.pages.borrow_mut().insert(tab, page);
        self.update_visibility();
        Ok(())
    }

    /// Only the active page of a visible browser runs at full speed.
    fn update_visibility(&self) {
        let pages: Vec<_> =
            self.shared.pages.borrow().iter().map(|(tab, page)| (*tab, page.clone())).collect();
        let active = self.shared.active.get().filter(|_| self.visible);
        for (tab, page) in &pages {
            if Some(*tab) != active {
                page.set_focused(false);
                page.hide();
            }
        }
        if let Some((_, page)) = pages.iter().find(|(tab, _)| Some(*tab) == active) {
            page.show();
            page.set_focused(true);
            self.shared.frame_due.set(true);
        }
    }

    fn touch(&self, pointer: i32, phase: TouchPhase, x: f32, y: f32) -> Result<(), EngineError> {
        let event_type = match phase {
            TouchPhase::Down => TouchEventType::Down,
            TouchPhase::Move => TouchEventType::Move,
            TouchPhase::Up => TouchEventType::Up,
            TouchPhase::Cancel => TouchEventType::Cancel,
        };
        self.input(InputEvent::Touch(TouchEvent::new(
            event_type,
            TouchId(pointer),
            DevicePoint::new(x, y).into(),
            TouchPointerType::Touch,
        )))
    }

    fn press(&self, key: EditKey) -> Result<(), EngineError> {
        let key = match key {
            EditKey::Backspace => NamedKey::Backspace,
            EditKey::Delete => NamedKey::Delete,
            EditKey::Enter => NamedKey::Enter,
            EditKey::Tab => NamedKey::Tab,
            EditKey::Left => NamedKey::ArrowLeft,
            EditKey::Right => NamedKey::ArrowRight,
            EditKey::Up => NamedKey::ArrowUp,
            EditKey::Down => NamedKey::ArrowDown,
        };
        for state in [KeyState::Down, KeyState::Up] {
            let event = KeyboardEvent::from_state_and_key(state, Key::Named(key));
            self.input(InputEvent::Keyboard(event))?;
        }
        Ok(())
    }

    /// Input arriving between tabs has no target and is dropped.
    fn input(&self, event: InputEvent) -> Result<(), EngineError> {
        if let Some(page) = self.shared.active_page() {
            page.notify_input_event(event);
        }
        Ok(())
    }

    fn clear_browsing_data(&self) {
        let types = StorageType::Cookies | StorageType::Local | StorageType::Session;
        let data = self.servo.site_data_manager();
        let sites: Vec<_> = data.site_data(types).iter().map(|site| site.name()).collect();
        let sites: Vec<_> = sites.iter().map(String::as_str).collect();
        data.clear_site_data(&sites, types);
        data.clear_cookies(None);
        self.servo.network_manager().clear_cache();
    }

    fn draw(&self) {
        let shared = &self.shared;
        let context = match &*shared.surface.borrow() {
            Some(surface) if surface.is_attached() && self.visible => surface.rendering_context(),
            // `frame_due` stays set, so the frame is drawn once that is possible.
            _ => return,
        };
        if !shared.frame_due.replace(false) {
            return;
        }
        if let Some(page) = shared.active_page() {
            page.paint();
            context.present();
        }
    }

    fn capture(&self) -> Result<image::RgbaImage, EngineError> {
        let context = self.shared.rendering_context().ok_or(EngineError::NoSurface)?;
        // Presenting swaps buffers, so draw again to have something to read.
        if let Some(page) = self.shared.active_page() {
            page.paint();
        }
        let area = DeviceIntRect::from_size(context.size2d().to_i32());
        context.read_to_image(area).ok_or(EngineError::NoSurface)
    }
}

impl RenderBackend for ServoBackend {
    fn execute(&mut self, command: EngineCommand) -> Result<(), EngineError> {
        match command {
            EngineCommand::AttachSurface { target, density } => self.attach(target, density)?,
            EngineCommand::ResizeSurface { width, height } => {
                self.resize(PhysicalSize::new(width.max(1), height.max(1)));
            },
            EngineCommand::DetachSurface => {
                if let Some(surface) = self.shared.surface.borrow_mut().as_mut() {
                    surface.detach();
                }
            },
            EngineCommand::SetVisible(visible) => {
                self.visible = visible;
                self.update_visibility();
            },
            EngineCommand::Load { tab, url } => self.load(tab, url)?,
            EngineCommand::Reload(tab) => self.require_page(tab)?.reload(),
            EngineCommand::Stop(tab) => {
                // Servo has no embedder call for this yet.
                self.require_page(tab)?.evaluate_javascript("window.stop()", |_| {});
            },
            EngineCommand::GoBack(tab) => {
                let page = self.require_page(tab)?;
                if page.can_go_back() {
                    page.go_back(1);
                }
            },
            EngineCommand::GoForward(tab) => {
                let page = self.require_page(tab)?;
                if page.can_go_forward() {
                    page.go_forward(1);
                }
            },
            EngineCommand::ActivateTab(tab) => {
                self.shared.active.set(tab);
                self.update_visibility();
            },
            EngineCommand::CloseTab(tab) => {
                self.waiting.remove(&tab);
                // Bound first: dropping a page calls into Servo, which must not
                // happen while `pages` is borrowed.
                let page = self.shared.pages.borrow_mut().remove(&tab);
                drop(page);
            },
            EngineCommand::Touch { pointer, phase, x, y } => self.touch(pointer, phase, x, y)?,
            EngineCommand::InsertText(text) => {
                self.input(InputEvent::Ime(ImeEvent::Commit(text)))?;
            },
            EngineCommand::PressKey(key) => self.press(key)?,
            EngineCommand::ClearBrowsingData => self.clear_browsing_data(),
            EngineCommand::Evaluate { script, reply } => match self.shared.active_page() {
                Some(page) => page.evaluate_javascript(script, |result| {
                    reply(match result {
                        Ok(value) => Ok(js_to_string(value)),
                        Err(error) => Err(EngineError::Script(format!("{error:?}"))),
                    });
                }),
                None => reply(Err(EngineError::NoSurface)),
            },
            EngineCommand::Capture { reply } => reply(self.capture()),
        }
        Ok(())
    }

    fn pump(&mut self) {
        self.servo.spin_event_loop();
        self.draw();
    }
}

impl Drop for ServoBackend {
    fn drop(&mut self) {
        // Delegates hold `shared`, which holds the pages; break the cycle.
        let pages = std::mem::take(&mut *self.shared.pages.borrow_mut());
        drop(pages);
    }
}

fn js_to_string(value: JSValue) -> String {
    match value {
        JSValue::String(text) => text,
        JSValue::Number(number) => number.to_string(),
        JSValue::Boolean(boolean) => boolean.to_string(),
        JSValue::Undefined => "undefined".to_owned(),
        JSValue::Null => "null".to_owned(),
        other => format!("{other:?}"),
    }
}
