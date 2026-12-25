//! The object exported to Kotlin.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use browser_core::{DownloadId, LaunchGuard, MemoryPressure, TabId, Url};
use browser_engine::{EngineCommand, EngineHandle, EngineOptions, Position};
use browser_net::{ProxyServer, certificate};
use browser_storage::BookmarkEdit;
use tokio::runtime::Runtime;
use tokio::sync::mpsc::{self, UnboundedSender};

use crate::controller::{Controller, Environment, Input};
use crate::diagnostics::Server;
use crate::logging;
use crate::services::{Services, crash_reports};
use crate::types::{
    AccessibilityAction, Bookmark, BrowserError, BrowserListener, BrowserOptions, CertificateInfo,
    HistoryItem, Key, Performance, Permission, PromptAnswer, Settings, SitePermission, Suggestion,
    Touch,
};

/// How often to log how smoothly pages are drawn, if there is something new.
const PERFORMANCE_LOG: Duration = Duration::from_secs(30);

/// Lets JNI code find an engine from a number that is safe to hold in Java.
static ENGINES: Mutex<Option<HashMap<u64, EngineHandle>>> = Mutex::new(None);

fn with_engines<T>(action: impl FnOnce(&mut HashMap<u64, EngineHandle>) -> T) -> T {
    let mut engines = ENGINES.lock().unwrap_or_else(PoisonError::into_inner);
    action(engines.get_or_insert_default())
}

#[cfg(target_os = "android")]
pub(crate) fn engine_for_token(token: u64) -> Option<EngineHandle> {
    with_engines(|engines| engines.get(&token).cloned())
}

#[derive(uniffi::Object)]
pub struct Browser {
    token: u64,
    inputs: UnboundedSender<Input>,
    engine: EngineHandle,
    pub(crate) services: Arc<Services>,
    clock: StartClock,
    pub(crate) server: Mutex<Option<Server>>,
    /// Stops when dropped.
    _proxy: ProxyServer,
    /// Runs the controller. `None` only while being dropped, like the other one.
    runtime: Option<Runtime>,
    /// Runs the proxy, downloads and everything else that talks to servers.
    pub(crate) network: Option<Runtime>,
}

#[derive(Clone, Copy)]
pub(crate) struct StartClock {
    created: Instant,
    since_launch: Duration,
}

/// Most functions queue a message and return at once. Those that return something, and
/// `new`, read files or wait for servers: call them from a background thread.
#[uniffi::export]
impl Browser {
    /// Loads the profile and starts the engine. The engine can only start once in the
    /// life of a process, so keep the object for as long.
    #[uniffi::constructor]
    pub fn new(
        options: BrowserOptions,
        listener: Arc<dyn BrowserListener>,
    ) -> Result<Arc<Self>, BrowserError> {
        let clock = StartClock {
            created: Instant::now(),
            since_launch: Duration::from_millis(options.millis_since_launch.into()),
        };
        let data_dir = PathBuf::from(options.data_dir);
        logging::init(crash_reports(&data_dir));
        let launch = LaunchGuard::begin(data_dir.join("launch"));
        std::fs::create_dir_all(&data_dir).map_err(BrowserError::start)?;
        let services = Arc::new(Services::open(&data_dir)?);

        let network = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("browser-net")
            .enable_all()
            .build()
            .map_err(BrowserError::start)?;
        // Without the proxy, nothing would look after DNS. So there is no way around it.
        let proxy = network
            .block_on(ProxyServer::start(services.resolver.clone()))
            .map_err(BrowserError::start)?;
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .thread_name("browser-core")
            .enable_time()
            .build()
            .map_err(BrowserError::start)?;

        let (inputs, receiver) = mpsc::unbounded_channel();
        let controller = Controller::new(services.clone(), data_dir.clone(), launch);
        let events = inputs.clone();
        let engine = EngineHandle::start_servo(
            EngineOptions {
                data_dir: data_dir.join("engine"),
                policy: services.policy.clone(),
                blocker: services.blocker.clone(),
                extensions: services.extensions.clone(),
                proxy_uri: Some(proxy.uri()),
                global_privacy_control: services.config().global_privacy_control,
                tab_ids: controller.tab_ids(),
            },
            Arc::new(move |event| {
                let _ = events.send(Input::Engine(event));
            }),
        )
        .map_err(BrowserError::start)?;
        let environment = Environment {
            engine: engine.clone(),
            network: network.handle().clone(),
            inputs: inputs.clone(),
            listener,
        };
        controller.spawn(runtime.handle(), environment, receiver).map_err(BrowserError::start)?;
        network.spawn(services.clone().maintain_filters());
        network.spawn(log_performance(clock));

        static NEXT_TOKEN: AtomicU64 = AtomicU64::new(1);
        let token = NEXT_TOKEN.fetch_add(1, Ordering::Relaxed);
        with_engines(|engines| engines.insert(token, engine.clone()));
        let browser = Self {
            token,
            inputs,
            engine,
            services,
            clock,
            server: Mutex::default(),
            _proxy: proxy,
            runtime: Some(runtime),
            network: Some(network),
        };
        browser.run_diagnostic_server();
        Ok(Arc::new(browser))
    }

    /// Identifies this browser to `NativeSurface.attach`.
    pub fn surface_token(&self) -> u64 {
        self.token
    }

    pub fn resize_surface(&self, width: u32, height: u32) {
        self.command(EngineCommand::ResizeSurface { width, height });
    }

    pub fn detach_surface(&self) {
        self.command(EngineCommand::DetachSurface);
    }

    /// Loads what the user typed: an address or search terms.
    pub fn open(&self, input: String) {
        self.input(Input::Open(input));
    }

    pub fn open_in_tab(&self, input: String, private: bool, background: bool) {
        self.input(Input::OpenInTab { text: input, private, background });
    }

    /// Opens an empty tab.
    pub fn new_tab(&self, private: bool) {
        self.input(Input::NewTab { private });
    }

    pub fn reload(&self) {
        self.input(Input::Reload);
    }

    pub fn stop(&self) {
        self.input(Input::Stop);
    }

    pub fn go_back(&self) {
        self.input(Input::Back);
    }

    pub fn go_forward(&self) {
        self.input(Input::Forward);
    }

    pub fn go_home(&self) {
        self.input(Input::Home);
    }

    pub fn close_tab(&self) {
        self.input(Input::CloseActiveTab);
    }

    pub fn close_private_tabs(&self) {
        self.input(Input::ClosePrivateTabs);
    }

    pub fn undo_close_tab(&self) {
        self.input(Input::UndoClose);
    }

    /// Shows the article of the page without everything around it, or the page again.
    pub fn toggle_reader(&self) {
        self.input(Input::ToggleReader);
    }

    pub fn activate_tab(&self, id: u64) {
        self.input(Input::Activate(TabId(id)));
    }

    pub fn close_tab_by_id(&self, id: u64) {
        self.input(Input::Close(TabId(id)));
    }

    /// Shows the next or previous tab, private or not like the current one.
    pub fn switch_tab(&self, forward: bool) {
        self.input(Input::Switch { forward });
    }

    /// Call before showing the tabs.
    pub fn update_thumbnail(&self) {
        self.input(Input::UpdateThumbnail);
    }

    /// Call when the app moves to the foreground or background.
    pub fn set_visible(&self, visible: bool) {
        self.input(Input::SetVisible(visible));
    }

    /// What pages are told that adapt to a dark system.
    pub fn set_dark_theme(&self, dark: bool) {
        self.command(EngineCommand::SetDarkTheme(dark));
    }

    /// These three are remembered for the site.
    pub fn set_zoom(&self, percent: u32) {
        self.input(Input::SetZoom(percent));
    }

    pub fn set_desktop_mode(&self, enabled: bool) {
        self.input(Input::SetDesktopMode(enabled));
    }

    pub fn set_shield(&self, enabled: bool) {
        self.input(Input::SetShield(enabled));
    }

    /// Searches the page. An empty text ends the search.
    pub fn find(&self, text: String) {
        self.input(Input::Find(text));
    }

    pub fn find_next(&self, forward: bool) {
        self.input(Input::FindNext { forward });
    }

    pub fn answer_prompt(&self, id: u64, answer: PromptAnswer) {
        self.input(Input::AnswerPrompt(id, answer));
    }

    /// Coordinates are in surface pixels. Goes straight to the engine thread to
    /// keep scrolling latency low.
    pub fn touch(&self, pointer: i32, phase: Touch, x: f32, y: f32) {
        self.command(EngineCommand::Touch { pointer, phase: phase.into(), x, y });
    }

    pub fn long_press(&self, x: f32, y: f32) {
        self.command(EngineCommand::LongPress { x, y });
    }

    pub fn insert_text(&self, text: String) {
        self.command(EngineCommand::InsertText(text));
    }

    pub fn press_key(&self, key: Key) {
        self.command(EngineCommand::PressKey(key.into()));
    }

    /// Downloads a link on the current page.
    pub fn start_download(&self, url: String) {
        self.input(Input::StartDownload(url));
    }

    pub fn pause_download(&self, id: u64) {
        self.input(Input::PauseDownload(download_id(id)));
    }

    /// Also tries a failed one again.
    pub fn resume_download(&self, id: u64) {
        self.input(Input::ResumeDownload(download_id(id)));
    }

    /// Stops a download if necessary and takes it off the list. A saved file stays.
    pub fn remove_download(&self, id: u64) {
        self.input(Input::RemoveDownload(download_id(id)));
    }

    /// The app copied a finished download to the shared folder, so the original can go.
    pub fn download_saved(&self, id: u64, public_uri: String) {
        self.input(Input::DownloadSaved(download_id(id), public_uri));
    }

    pub fn provide_clipboard(&self, id: u64, text: Option<String>) {
        let answer = text.map_or(PromptAnswer::Dismiss, |text| PromptAnswer::Text { text });
        self.input(Input::AnswerPrompt(id, answer));
    }

    pub fn provide_location(&self, latitude: f64, longitude: f64, accuracy: f64) {
        let position = Position { latitude, longitude, accuracy };
        self.command(EngineCommand::ProvidePosition(Ok(position)));
    }

    pub fn location_failed(&self, reason: String) {
        self.command(EngineCommand::ProvidePosition(Err(reason)));
    }

    /// Android needs memory, so tabs in the background give up their pages.
    pub fn trim_memory(&self, critical: bool) {
        self.input(Input::TrimMemory(if critical {
            MemoryPressure::Critical
        } else {
            MemoryPressure::Moderate
        }));
    }

    /// The answers of the old network's DNS server need not be right in the new one.
    pub fn network_changed(&self) {
        self.services.resolver.clear_cache();
    }

    /// Whether a screen reader is running. Then the listener is told what is on the page.
    pub fn set_accessibility(&self, enabled: bool) {
        self.command(EngineCommand::SetAccessibility(enabled));
    }

    pub fn accessibility_action(&self, node: u32, action: AccessibilityAction) {
        self.command(EngineCommand::AccessibilityAction { node, action: action.into() });
    }

    pub fn settings(&self) -> Settings {
        (&self.services.config()).into()
    }

    pub fn update_settings(&self, settings: Settings) -> Result<(), BrowserError> {
        let before = self.services.config();
        self.services.change_config(|config| Ok(settings.apply_to(config)))?;
        self.input(Input::ConfigChanged);
        self.run_diagnostic_server();
        if before.block_annoyances != self.services.config().block_annoyances
            && let Some(network) = &self.network
        {
            // The rules on the device at once, and the missing list when it arrives.
            let services = self.services.clone();
            network.spawn(async move {
                services.install_filters().await;
                if let Err(error) = services.update_filters(false).await {
                    tracing::warn!(%error, "could not load the list of cookie notices");
                }
            });
        }
        Ok(())
    }

    /// A JPEG.
    pub fn thumbnail(&self, tab: u64) -> Option<Vec<u8>> {
        self.services.thumbnails.get(TabId(tab))
    }

    /// Bookmarks and visited pages for what was typed so far.
    pub fn suggestions(&self, text: String, limit: u32) -> Vec<Suggestion> {
        converted(self.services.storage.suggestions(&text, limit))
    }

    pub fn bookmarks(&self, parent: Option<i64>) -> Vec<Bookmark> {
        converted(self.services.storage.bookmarks(parent))
    }

    pub fn search_bookmarks(&self, text: String) -> Vec<Bookmark> {
        converted(self.services.storage.search_bookmarks(&text, 200))
    }

    pub fn bookmark_of(&self, url: String) -> Option<Bookmark> {
        converted(self.services.storage.bookmarks_of(&url)).into_iter().next()
    }

    pub fn add_bookmark(
        &self,
        url: String,
        title: String,
        parent: Option<i64>,
        tags: Vec<String>,
    ) -> Result<i64, BrowserError> {
        let id = self.services.storage.add_bookmark(&url, &title, parent, &tags)?;
        self.input(Input::LibraryChanged);
        Ok(id)
    }

    pub fn add_bookmark_folder(
        &self,
        title: String,
        parent: Option<i64>,
    ) -> Result<i64, BrowserError> {
        Ok(self.services.storage.add_bookmark_folder(&title, parent)?)
    }

    pub fn update_bookmark(&self, bookmark: Bookmark) -> Result<(), BrowserError> {
        let Bookmark { id, parent, title, url, tags } = bookmark;
        self.services.storage.update_bookmark(id, &BookmarkEdit { parent, title, url, tags })?;
        self.input(Input::LibraryChanged);
        Ok(())
    }

    /// Deletes a bookmark, or a folder and everything in it.
    pub fn delete_bookmark(&self, id: i64) -> Result<(), BrowserError> {
        self.services.storage.delete_bookmark(id)?;
        self.input(Input::LibraryChanged);
        Ok(())
    }

    /// The latest first. An empty text finds everything.
    pub fn history(&self, text: String, limit: u32, offset: u32) -> Vec<HistoryItem> {
        converted(self.services.storage.history(&text, limit, offset))
    }

    pub fn delete_history_item(&self, id: i64) -> Result<(), BrowserError> {
        Ok(self.services.storage.delete_history_item(id)?)
    }

    pub fn clear_history(&self) -> Result<(), BrowserError> {
        Ok(self.services.storage.clear_history()?)
    }

    pub fn site_permissions(&self) -> Vec<SitePermission> {
        let stored = self.services.storage.permissions().unwrap_or_else(|error| {
            tracing::error!(%error, "could not read the permissions");
            Vec::new()
        });
        let known = stored.into_iter().filter_map(|entry| {
            let permission = Permission::from_key(&entry.permission)?;
            Some(SitePermission { host: entry.host, permission, allowed: entry.allowed })
        });
        known.collect()
    }

    pub fn forget_site_permission(
        &self,
        host: String,
        permission: Permission,
    ) -> Result<(), BrowserError> {
        Ok(self.services.storage.forget_permission(&host, permission.key())?)
    }

    /// Connects to the server of a page to look at its certificate.
    pub fn certificate(&self, url: String) -> Result<CertificateInfo, BrowserError> {
        let invalid = || BrowserError::Invalid("This page has no certificate.".to_owned());
        let url = Url::parse(&url).map_err(|_| invalid())?;
        let (Some(host), "https") = (url.host_str(), url.scheme()) else { return Err(invalid()) };
        let port = url.port_or_known_default().unwrap_or(443);
        let network = self.network.as_ref().ok_or_else(invalid)?;
        network
            .block_on(certificate::inspect(host, port, &self.services.resolver))
            .map(Into::into)
            .map_err(|error| BrowserError::Network(error.to_string()))
    }

    pub fn performance(&self) -> Performance {
        self.clock().performance()
    }

    /// Downloads the lists of ads and trackers now.
    pub fn update_filters(&self) -> Result<(), BrowserError> {
        let Some(network) = &self.network else { return Ok(()) };
        network
            .block_on(self.services.update_filters(true))
            .map_err(|error| BrowserError::Network(error.to_string()))
    }
}

impl Browser {
    pub(crate) fn clock(&self) -> StartClock {
        self.clock
    }

    /// Direct access to the engine, for tests on a development machine.
    pub fn engine(&self) -> &EngineHandle {
        &self.engine
    }

    pub(crate) fn input(&self, input: Input) {
        // Fails only if the engine died, which the listener was already told.
        let _ = self.inputs.send(input);
    }

    fn command(&self, command: EngineCommand) {
        let _ = self.engine.send(command);
    }
}

impl Drop for Browser {
    fn drop(&mut self) {
        with_engines(|engines| engines.remove(&self.token));
        self.engine.shut_down();
        for runtime in [self.runtime.take(), self.network.take()].into_iter().flatten() {
            // Kotlin may drop the last reference on the UI thread; do not wait.
            runtime.shutdown_background();
        }
    }
}

// Kotlin counts with unsigned numbers, but no id is that large.
fn download_id(id: u64) -> DownloadId {
    DownloadId(i64::try_from(id).unwrap_or(i64::MAX))
}

/// A list for the user. If the database cannot be read, an empty one has to do.
pub(crate) fn converted<T: Into<U>, U>(result: browser_storage::Result<Vec<T>>) -> Vec<U> {
    let items = result.unwrap_or_else(|error| {
        tracing::error!(%error, "could not read from the database");
        Vec::new()
    });
    items.into_iter().map(Into::into).collect()
}

impl StartClock {
    pub(crate) fn performance(self) -> Performance {
        let drawn = browser_engine::performance();
        let startup =
            drawn.first_frame.map(|at| at.duration_since(self.created) + self.since_launch);
        Performance {
            startup_millis: startup.map(|time| time.as_millis().try_into().unwrap_or(u32::MAX)),
            frames: drawn.frames,
            slow_frames: drawn.slow_frames,
            median_frame_micros: drawn.median_frame_micros,
            p95_frame_micros: drawn.p95_frame_micros,
            refresh_period_micros: drawn.refresh_period_micros,
            resident_megabytes: resident_megabytes().unwrap_or(0),
        }
    }
}

/// From a line like `VmRSS:     123456 kB`.
fn resident_megabytes() -> Option<u32> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let line = status.lines().find_map(|line| line.strip_prefix("VmRSS:"))?;
    let kilobytes: u32 = line.split_whitespace().next()?.parse().ok()?;
    Some(kilobytes / 1024)
}

/// Writes a line that benchmarks can pick up with `adb logcat -s RustBrowser`.
async fn log_performance(clock: StartClock) {
    let mut frames = 0;
    loop {
        tokio::time::sleep(PERFORMANCE_LOG).await;
        let now = clock.performance();
        if now.frames == frames {
            continue;
        }
        frames = now.frames;
        tracing::info!(
            startup_ms = now.startup_millis.unwrap_or(0),
            frames,
            slow_frames = now.slow_frames,
            median_us = now.median_frame_micros,
            p95_us = now.p95_frame_micros,
            refresh_us = now.refresh_period_micros,
            memory_mb = now.resident_megabytes,
            "performance"
        );
    }
}
