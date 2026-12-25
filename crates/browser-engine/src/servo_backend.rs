//! [`RenderBackend`] implemented with Servo.

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use browser_core::TabId;
use browser_net::{Decision, RequestInfo};
use dpi::PhysicalSize;
use image::codecs::jpeg::JpegEncoder;
use net::browser_hooks;
use servo::{
    DeviceIntRect, DevicePoint, GeolocationError, GeolocationPositionData, ImeEvent, InputEvent,
    JSValue, Key, KeyState, KeyboardEvent, MouseButton, MouseButtonAction, MouseButtonEvent,
    MouseMoveEvent, NamedKey, Opts, Preferences, Servo, ServoBuilder, StorageType, TouchEvent,
    TouchEventType, TouchId, TouchPointerType, WebView, WebViewBuilder,
};
use url::Url;

use crate::accessibility::{AccessibilityAction, AccessibleNode};
use crate::backend::{
    EditKey, EngineCommand, EngineError, EngineEvent, EngineOptions, EventSink, LoadPhase,
    PageOptions, RenderBackend, TouchPhase,
};
use crate::page::{PageState, Shared, SharedOptions, Substitute};
use crate::scripts;
use crate::stats::STATS;
use crate::surface::{Surface, SurfaceTarget};
use crate::waker::EngineWaker;

/// Tells our patched Servo to keep a new page private; see
/// `third_party/servo-constellation/README.md`.
const PRIVATE_PREFIX: &str = "browser-private:";
const THUMBNAIL_QUALITY: u8 = 70;

/// A page to load, and the copy to show instead if there is one.
struct Load {
    url: Url,
    options: PageOptions,
    saved: Option<String>,
}

/// How long the buffers of a window can take to follow its size.
const SETTLING: Duration = Duration::from_millis(500);

pub struct ServoBackend {
    // Declared before `servo` so that pages and the GL context are dropped first.
    shared: Rc<Shared>,
    /// Loads requested before there was a surface to create a page with.
    waiting: HashMap<TabId, Load>,
    /// When the window got its size, until it has settled.
    resized: Cell<Option<Instant>>,
    waker: EngineWaker,
    visible: bool,
    accessibility: bool,
    /// What the screen reader was told last.
    accessible: Vec<AccessibleNode>,
    servo: Servo,
}

impl ServoBackend {
    pub fn new(options: EngineOptions, waker: EngineWaker, events: EventSink) -> Self {
        // All three are set even without a proxy, or Servo would take one from the
        // environment.
        let proxy = options.proxy_uri.unwrap_or_default();
        let preferences = Preferences {
            viewport_meta_enabled: true,
            network_http_proxy_uri: proxy.clone(),
            network_https_proxy_uri: proxy,
            network_http_no_proxy: String::new(),
            dom_permissions_enabled: true,
            dom_geolocation_enabled: true,
            dom_async_clipboard_enabled: true,
            accessibility_enabled: true,
            ..Default::default()
        };

        let servo = ServoBuilder::default()
            .opts(Opts { config_dir: Some(options.data_dir), ..Default::default() })
            .preferences(preferences)
            .event_loop_waker(Box::new(waker.clone()))
            .build();
        let shared = Shared::new(
            servo.clone(),
            SharedOptions {
                events,
                policy: options.policy,
                blocker: options.blocker,
                extensions: options.extensions,
                global_privacy_control: options.global_privacy_control,
                tab_ids: options.tab_ids,
            },
        );
        Self {
            shared,
            waiting: HashMap::new(),
            resized: Cell::default(),
            waker,
            visible: true,
            accessibility: false,
            accessible: Vec::new(),
            servo,
        }
    }

    fn require_page(&self, tab: TabId) -> Result<(WebView, Rc<PageState>), EngineError> {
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

        for (_, view) in self.shared.all_views() {
            view.set_hidpi_scale_factor(self.shared.scale());
        }
        self.resize(size);
        for (tab, load) in std::mem::take(&mut self.waiting) {
            self.load(tab, load)?;
        }
        Ok(())
    }

    fn resize(&self, size: PhysicalSize<u32>) {
        // Resizing one page resizes the context, and through it all others.
        let active = self.shared.active_page().map(|(view, _)| view);
        let any = || self.shared.all_views().pop().map(|(_, view)| view);
        if let Some(view) = active.or_else(any) {
            view.resize(size);
        } else if let Some(context) = self.shared.rendering_context() {
            context.resize(size);
        }
        for (tab, view) in self.shared.all_views() {
            if let Some((_, state)) = self.shared.page(tab) {
                self.shared.apply_zoom(&view, &state);
            }
        }
        // A new or resized window starts out empty.
        self.shared.frame_due.set(true);
        self.resized.set(Some(Instant::now()));
    }

    /// Follows the request policy to the address it wants to be loaded in the end. Doing
    /// that here avoids a visible detour through the others.
    fn final_address(&self, mut url: Url) -> Url {
        // Without parameters first, and then over HTTPS.
        for _ in 0..2 {
            match self.shared.policy.evaluate(&RequestInfo::document(url.clone())) {
                Decision::Upgrade(better) | Decision::Clean(better) => url = better,
                _ => break,
            }
        }
        url
    }

    fn load(&mut self, tab: TabId, load: Load) -> Result<(), EngineError> {
        if let Some((view, state)) = self.shared.page(tab) {
            let private = state.options.get().private;
            let load = Load { options: PageOptions { private, ..load.options }, ..load };
            if !state.shown.get() {
                // Servo ignores a new address while it waits for the very first one.
                self.shared.close_page(tab);
                return self.load(tab, load);
            }
            self.shared.apply_options(&view, &state, load.options);
            let is_saved = load.saved.is_some();
            state.substitute.replace(load.saved.map(Substitute::Saved));
            view.load(if is_saved { load.url } else { self.final_address(load.url) });
            return Ok(());
        }
        let Some(context) = self.shared.rendering_context() else {
            self.waiting.insert(tab, load);
            return Ok(());
        };
        let Load { url, options, saved } = load;
        let url = if saved.is_some() { url } else { self.final_address(url) };
        let start = if options.private {
            Url::parse(&format!("{PRIVATE_PREFIX}{url}"))
                .map_err(|error| EngineError::Script(error.to_string()))?
        } else {
            url
        };
        // The options and the copy are applied right after the page is created. That is in
        // time for the first request, which waits for this thread to let it through.
        let builder = WebViewBuilder::new(&self.servo, context).url(start);
        self.shared.create_page(tab, options, builder);
        if let Some((_, state)) = self.shared.page(tab) {
            state.substitute.replace(saved.map(Substitute::Saved));
        }
        self.update_visibility();
        Ok(())
    }

    /// Only the active page of a visible browser runs at full speed.
    fn update_visibility(&self) {
        let pages = self.shared.all_views();
        let active = self.shared.active.get().filter(|_| self.visible);
        STATS.pause();
        for (tab, view) in &pages {
            if Some(*tab) != active {
                if self.visible {
                    self.shared.dismiss_prompts(*tab);
                }
                view.set_focused(false);
                view.hide();
                self.set_accessibility(*tab, false);
            }
        }
        if let Some((tab, view)) = pages.iter().find(|(tab, _)| Some(*tab) == active) {
            view.show();
            view.set_focused(true);
            self.set_accessibility(*tab, self.accessibility);
            self.shared.frame_due.set(true);
        }
    }

    fn set_accessibility(&self, tab: TabId, active: bool) {
        if let Some((view, state)) = self.shared.page(tab) {
            view.set_accessibility_active(active);
            if !active {
                state.accessibility.borrow_mut().clear();
            }
        }
    }

    fn touch(&self, pointer: i32, phase: TouchPhase, x: f32, y: f32) {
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
        )));
        if phase == TouchPhase::Down && pointer == 0 {
            let events = self.shared.clone();
            self.script(scripts::at_top(x, y), move |result| {
                events.emit(EngineEvent::PageAtTop(result == Ok(JSValue::Boolean(true))));
            });
        }
    }

    /// Servo opens context menus only for the right mouse button.
    fn long_press(&self, x: f32, y: f32) {
        let point = DevicePoint::new(x, y);
        // The finger must not click or scroll any more when it is lifted.
        self.input(InputEvent::Touch(TouchEvent::new(
            TouchEventType::Cancel,
            TouchId(0),
            point.into(),
            TouchPointerType::Touch,
        )));
        self.click(MouseButton::Secondary, x, y);
    }

    fn click(&self, button: MouseButton, x: f32, y: f32) {
        let point = DevicePoint::new(x, y);
        self.input(InputEvent::MouseMove(MouseMoveEvent::new(point.into())));
        for action in [MouseButtonAction::Down, MouseButtonAction::Up] {
            let event = MouseButtonEvent::new(action, button, point.into());
            self.input(InputEvent::MouseButton(event));
        }
    }

    fn press(&self, key: EditKey) {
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
            self.input(InputEvent::Keyboard(event));
        }
    }

    /// Input arriving between tabs has no target and is dropped.
    fn input(&self, event: InputEvent) {
        if let Some((view, _)) = self.shared.active_page() {
            view.notify_input_event(event);
        }
    }

    /// Runs a script in the active page, if there is one.
    fn script(
        &self,
        script: impl ToString,
        done: impl FnOnce(Result<JSValue, servo::JavaScriptEvaluationError>) + 'static,
    ) {
        if let Some((view, _)) = self.shared.active_page() {
            view.evaluate_javascript(script, done);
        }
    }

    fn find(&self, script: String) {
        let Some(tab) = self.shared.active.get() else { return };
        let shared = self.shared.clone();
        self.script(script, move |result| {
            if let Ok(JSValue::String(result)) = result
                && let Some((current, total)) = scripts::parse_find_result(&result)
            {
                shared.emit(EngineEvent::FindResult { tab, current, total });
            }
        });
    }

    /// Works by position, because Servo's own actions only know a click, and one that
    /// pages can tell from a real one.
    fn accessibility_action(&self, id: u32, action: AccessibilityAction) {
        let node = self.accessible.iter().find(|node| node.id == id);
        let center = node.map(|AccessibleNode { bounds: [left, top, right, bottom], .. }| {
            ((left + right) as f32 / 2.0, (top + bottom) as f32 / 2.0)
        });
        match (action, center) {
            (AccessibilityAction::ScrollForward, _) => {
                self.script(scripts::scroll_page(true), |_| {});
            }
            (AccessibilityAction::ScrollBackward, _) => {
                self.script(scripts::scroll_page(false), |_| {});
            }
            (AccessibilityAction::Focus, Some((x, y))) => {
                self.script(scripts::focus(x, y), |_| {});
            }
            (AccessibilityAction::SetText(text), Some((x, y))) => {
                self.script(scripts::set_text(x, y, &text), |_| {});
            }
            (AccessibilityAction::Click, Some((x, y))) => self.click(MouseButton::Primary, x, y),
            (_, None) => {}
        }
    }

    fn clear_site_data(&self) {
        let types = StorageType::Cookies | StorageType::Local | StorageType::Session;
        let data = self.servo.site_data_manager();
        let sites: Vec<_> = data.site_data(types).iter().map(|site| site.name()).collect();
        let sites: Vec<_> = sites.iter().map(String::as_str).collect();
        data.clear_site_data(&sites, types);
        data.clear_cookies(None);
        // Servo's own way leaves out sites without a domain name.
        storage::browser_hooks::clear_web_storage(false);
    }

    fn draw(&self) {
        let shared = &self.shared;
        let attached = shared.surface.borrow().as_ref().is_some_and(Surface::is_attached);
        if !attached || !self.visible {
            // `frame_due` stays set, so the frame is drawn once that is possible.
            return;
        }
        if !shared.frame_due.replace(false) {
            return;
        }
        if let Some((view, _)) = shared.active_page() {
            view.paint();
            if !shared.surface.borrow_mut().as_mut().is_some_and(Surface::present) {
                return;
            }
            STATS.drawn();
            // The buffers of the first frames can still have the size from before, which
            // leaves a part of the window black. A page without changes would never draw
            // over that, so go on for a moment. Presenting waits for the display.
            match self.resized.get() {
                Some(since) if since.elapsed() < SETTLING => {
                    shared.frame_due.set(true);
                    self.waker.wake();
                }
                _ => self.resized.set(None),
            }
        }
    }

    fn capture(&self) -> Result<image::RgbaImage, EngineError> {
        let context = match &*self.shared.surface.borrow() {
            Some(surface) if surface.is_attached() => surface.rendering_context(),
            _ => return Err(EngineError::NoSurface),
        };
        // Presenting swaps buffers, so draw again to have something to read.
        if let Some((view, _)) = self.shared.active_page() {
            view.paint();
        }
        let area = DeviceIntRect::from_size(context.size2d().to_i32());
        context.read_to_image(area).ok_or(EngineError::NoSurface)
    }

    fn thumbnail(&self, max_width: u32) -> Result<Vec<u8>, EngineError> {
        let image = self.capture()?;
        let width = image.width().min(max_width.max(1));
        let height =
            (u64::from(image.height()) * u64::from(width) / u64::from(image.width())) as u32;
        let small = image::imageops::thumbnail(&image, width, height.max(1));
        let small = image::DynamicImage::ImageRgba8(small).into_rgb8();
        let mut jpeg = Vec::new();
        JpegEncoder::new_with_quality(&mut jpeg, THUMBNAIL_QUALITY)
            .encode_image(&small)
            .map_err(|error| EngineError::Surface(error.to_string()))?;
        Ok(jpeg)
    }

    fn report_accessibility(&mut self) {
        let Some((_, state)) = self.shared.active_page().filter(|_| self.accessibility) else {
            return;
        };
        let Some(context) = self.shared.rendering_context() else { return };
        let size = context.size2d();
        let mut tree = state.accessibility.borrow_mut();
        if let Some(nodes) = tree.take_changes(f64::from(size.width), f64::from(size.height))
            && nodes != self.accessible
        {
            self.accessible = nodes.clone();
            self.shared.emit(EngineEvent::AccessibilityTree(nodes));
        }
    }
}

impl RenderBackend for ServoBackend {
    fn execute(&mut self, command: EngineCommand) -> Result<(), EngineError> {
        match command {
            EngineCommand::AttachSurface { target, density } => self.attach(target, density)?,
            EngineCommand::ResizeSurface { width, height } => {
                self.resize(PhysicalSize::new(width.max(1), height.max(1)));
            }
            EngineCommand::DetachSurface => {
                if let Some(surface) = self.shared.surface.borrow_mut().as_mut() {
                    surface.detach();
                }
            }
            EngineCommand::SetVisible(visible) => {
                self.visible = visible;
                self.update_visibility();
            }
            EngineCommand::Load { tab, url, options } => {
                self.load(tab, Load { url, options, saved: None })?;
            }
            EngineCommand::ShowSaved { tab, url, options, html } => {
                self.load(tab, Load { url, options, saved: Some(html) })?;
            }
            EngineCommand::ReportConsole(enabled) => self.shared.reports_console.set(enabled),
            EngineCommand::Reload(tab) => self.require_page(tab)?.0.reload(),
            EngineCommand::Stop(tab) => {
                match self.shared.page(tab) {
                    // Servo has no embedder call for this yet.
                    Some((view, state)) if state.shown.get() => {
                        view.evaluate_javascript("window.stop()", |_| {});
                    }
                    // There is nothing yet that could run a script.
                    _ => {
                        self.waiting.remove(&tab);
                        self.shared.close_page(tab);
                    }
                }
                // Servo only reports this if the page on screen was still loading.
                self.shared.emit(EngineEvent::Load { tab, phase: LoadPhase::Stopped });
            }
            EngineCommand::GoBack(tab) => {
                let (view, _) = self.require_page(tab)?;
                if view.can_go_back() {
                    view.go_back(1);
                }
            }
            EngineCommand::GoForward(tab) => {
                let (view, _) = self.require_page(tab)?;
                if view.can_go_forward() {
                    view.go_forward(1);
                }
            }
            EngineCommand::GoBy { tab, steps } => {
                let (view, _) = self.require_page(tab)?;
                // Servo ignores steps beyond the end, but not without a complaint.
                let distance = steps.unsigned_abs() as usize;
                if steps < 0 && view.can_go_back() {
                    view.go_back(distance);
                } else if steps > 0 && view.can_go_forward() {
                    view.go_forward(distance);
                }
            }
            EngineCommand::ActivateTab(tab) => {
                self.shared.active.set(tab);
                self.accessible.clear();
                self.update_visibility();
            }
            EngineCommand::CloseTab(tab) => {
                self.waiting.remove(&tab);
                self.shared.close_page(tab);
            }
            EngineCommand::Touch { pointer, phase, x, y } => self.touch(pointer, phase, x, y),
            EngineCommand::LongPress { x, y } => self.long_press(x, y),
            EngineCommand::InsertText(text) => self.input(InputEvent::Ime(ImeEvent::Commit(text))),
            EngineCommand::PressKey(key) => self.press(key),
            EngineCommand::AnswerPrompt { id, answer } => self.shared.answer_prompt(id, answer),
            EngineCommand::SetZoom { tab, zoom } => {
                let (view, state) = self.require_page(tab)?;
                let options = PageOptions { zoom, ..state.options.get() };
                self.shared.apply_options(&view, &state, options);
            }
            EngineCommand::SetDesktopMode { tab, enabled } => {
                let (view, state) = self.require_page(tab)?;
                let options = PageOptions { desktop: enabled, ..state.options.get() };
                self.shared.apply_options(&view, &state, options);
            }
            EngineCommand::SetDarkTheme(dark) => {
                self.shared.dark.set(dark);
                for (_, view) in self.shared.all_views() {
                    view.notify_theme_change(self.shared.theme());
                }
            }
            EngineCommand::Find(text) => self.find(scripts::find(&text, 0)),
            EngineCommand::FindNext { forward } => self.find(scripts::find_next(forward)),
            EngineCommand::ReadPage { reply } => match self.shared.active_page() {
                Some((view, _)) => view.evaluate_javascript(scripts::PAGE_SOURCE, |result| {
                    reply(match result {
                        Ok(JSValue::String(html)) => Ok(html),
                        _ => Err(EngineError::Script("the page cannot be read".into())),
                    });
                }),
                None => reply(Err(EngineError::NoSurface)),
            },
            EngineCommand::ShowReader { tab, html } => {
                let (view, state) = self.require_page(tab)?;
                state.substitute.replace(Some(Substitute::Reader(html)));
                view.reload();
            }
            EngineCommand::Thumbnail { max_width, reply } => reply(self.thumbnail(max_width)),
            EngineCommand::ProvidePosition(position) => {
                self.shared.provide_position(match position {
                    Ok(at) => {
                        Ok(GeolocationPositionData::new(at.latitude, at.longitude, at.accuracy))
                    }
                    Err(reason) => Err(GeolocationError::position_unavailable(reason)),
                });
            }
            EngineCommand::SetAccessibility(enabled) => {
                self.accessibility = enabled;
                self.accessible.clear();
                self.update_visibility();
            }
            EngineCommand::AccessibilityAction { node, action } => {
                self.accessibility_action(node, action);
            }
            EngineCommand::Cookies { url, private, reply } => {
                reply(Ok(browser_hooks::cookies_for_url(&url.into(), private)));
            }
            EngineCommand::ClearBrowsingData { sites, cache, reply } => {
                if sites {
                    self.clear_site_data();
                }
                if cache {
                    self.servo.network_manager().clear_cache();
                }
                reply(Ok(()));
            }
            EngineCommand::ClearPrivateData => {
                browser_hooks::clear_private_data();
                storage::browser_hooks::clear_web_storage(true);
            }
            EngineCommand::Evaluate { script, reply } => match self.shared.active_page() {
                Some((view, _)) => view.evaluate_javascript(script, |result| {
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
        for (view, script) in self.shared.scripts_due.take() {
            view.evaluate_javascript(script, |_| {});
        }
        self.report_accessibility();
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
