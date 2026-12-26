//! The object exported to Kotlin.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use browser_core::{DownloadId, LaunchGuard, MemoryPressure, TabId, TabIdAllocator, Url};
use browser_engine::EngineEvent;
use browser_net::{BlockReason, Decision, ResourceKind, certificate, probe};
use browser_storage::BookmarkEdit;
use tokio::runtime::Runtime;
use tokio::sync::mpsc::{self, UnboundedSender};

use crate::controller::{Controller, Environment, Input};
use crate::diagnostics::Server;
use crate::logging;
use crate::port::{
    EngineNews, EnginePort, EngineReply, PageAdditions, PageRequest, PageTap, Pending, Verdict,
    carry_out, connect, refusal,
};
use crate::services::{Services, crash_reports};
use crate::types::{
    AppFacts, BlockedHost, Bookmark, BrowserError, BrowserListener, BrowserOptions,
    CertificateInfo, CheckStep, HistoryItem, NetworkState, PageEvent, Performance, Permission,
    PromptAnswer, Settings, ShieldChoices, SitePermission, Suggestion,
};

/// The controller answers at once, unless it is gone.
pub(crate) const ANSWER: Duration = Duration::from_secs(5);

#[derive(uniffi::Object)]
pub struct Browser {
    inputs: UnboundedSender<Input>,
    pending: Arc<Pending>,
    tab_ids: TabIdAllocator,
    pub(crate) services: Arc<Services>,
    clock: StartClock,
    pub(crate) server: Mutex<Option<Server>>,
    /// Runs the controller. `None` only while being dropped, like the other one.
    runtime: Option<Runtime>,
    /// Runs downloads and everything else that talks to servers.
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
    /// Loads the profile. From then on, `engine` is told what to do.
    #[uniffi::constructor]
    pub fn new(
        options: BrowserOptions,
        listener: Arc<dyn BrowserListener>,
        engine: Arc<dyn EnginePort>,
    ) -> Result<Arc<Self>, BrowserError> {
        let clock = StartClock {
            created: Instant::now(),
            since_launch: Duration::from_millis(options.millis_since_launch.into()),
        };
        let data_dir = PathBuf::from(options.data_dir);
        logging::init(crash_reports(&data_dir));
        let launch = LaunchGuard::begin(data_dir.join("launch"));
        std::fs::create_dir_all(&data_dir).map_err(BrowserError::start)?;
        let services = Arc::new(Services::open(&data_dir, options.engine_version)?);

        let network = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("browser-net")
            .enable_all()
            .build()
            .map_err(BrowserError::start)?;
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .thread_name("browser-core")
            .enable_time()
            .build()
            .map_err(BrowserError::start)?;

        let (inputs, receiver) = mpsc::unbounded_channel();
        let controller = Controller::new(services.clone(), data_dir.clone(), launch);
        let (pending, tab_ids) = (Arc::new(Pending::default()), controller.tab_ids());
        let environment = Environment {
            engine: connect(engine, pending.clone()),
            network: network.handle().clone(),
            inputs: inputs.clone(),
            listener,
        };
        controller.spawn(runtime.handle(), environment, receiver).map_err(BrowserError::start)?;
        network.spawn(services.clone().maintain_filters());
        let browser = Self {
            inputs,
            pending,
            tab_ids,
            services,
            clock,
            server: Mutex::default(),
            runtime: Some(runtime),
            network: Some(network),
        };
        browser.run_diagnostic_server();
        Ok(Arc::new(browser))
    }

    /// Something happened in the engine.
    pub fn engine_news(&self, news: EngineNews) {
        match news.into_event() {
            Some(event) => self.input(Input::Engine(event)),
            None => tracing::debug!("the engine reported an address that is none"),
        }
    }

    /// The answer to an `EngineCall` that has a request number.
    pub fn engine_replied(&self, request: u64, reply: EngineReply) {
        self.pending.answer(request, reply);
    }

    /// The number for a tab that a page opens.
    pub fn next_tab_id(&self) -> u64 {
        self.tab_ids.next_id().0
    }

    /// What to do with the requests that a page is about to make, in the same order. Only
    /// computes, and so quickly that any thread will do.
    pub fn judge(&self, requests: Vec<PageRequest>) -> Vec<Verdict> {
        requests.iter().map(|request| self.judge_one(request)).collect()
    }

    /// What to add to a page. Any thread will do for this as well.
    pub fn page_additions(&self, url: String) -> PageAdditions {
        let Ok(url) = Url::parse(&url) else { return PageAdditions::default() };
        let extras = self.services.extensions.for_page(&url);
        let hidden = self.services.blocker.stylesheet(&url);
        PageAdditions {
            styles: hidden.into_iter().chain(extras.styles).collect(),
            scripts: extras.scripts,
            procedures: self.services.blocker.procedures(&url),
        }
    }

    /// Code to run in a page before its own. Any thread will do.
    pub fn page_scripts(&self, url: String) -> String {
        Url::parse(&url).map(|url| self.services.blocker.scripts(&url)).unwrap_or_default()
    }

    /// Whether to keep a window from opening that a page wants to open. `url` is `None` while
    /// it is empty.
    pub fn refuses_window(
        &self,
        tab: u64,
        page: String,
        url: Option<String>,
        tap: Option<PageTap>,
    ) -> bool {
        let Ok(page) = Url::parse(&page) else { return false };
        let url = url.and_then(|url| Url::parse(&url).ok());
        let tap = tap.map(browser_net::Tap::from);
        let refuses = self.services.blocker.refuses_window(&page, url.as_ref(), tap.as_ref());
        if refuses {
            let reason = "a window that nobody asked for".to_owned();
            let (tab, url) = (Some(TabId(tab)), url.unwrap_or(page));
            self.input(Input::Engine(EngineEvent::RequestBlocked {
                tab,
                url,
                reason,
                is_ad: true,
            }));
        }
        refuses
    }

    /// CSS that hides ads by the names that occur on a page.
    pub fn hiding_rules(&self, url: String, classes: Vec<String>, ids: Vec<String>) -> String {
        let Ok(url) = Url::parse(&url) else { return String::new() };
        let selectors = self.services.blocker.generic_selectors(&url, &classes, &ids);
        selectors.iter().map(|it| format!("{it}{{display:none!important}}\n")).collect()
    }

    /// What the phone knows about its connection.
    pub fn set_network(&self, network: NetworkState) {
        self.input(Input::SetNetwork(network));
    }

    /// Loads the page that failed without encryption, and its site from now on.
    pub fn go_insecure(&self) {
        self.input(Input::GoInsecure);
    }

    /// The text for "Copy error report".
    pub fn error_report(&self, app: AppFacts) -> String {
        let (reply, answer) = std::sync::mpsc::channel();
        self.input(Input::ErrorReport(app, reply));
        answer.recv_timeout(ANSWER).unwrap_or_default()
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

    /// Closes all others. One undo brings them back together.
    pub fn close_normal_tabs(&self) {
        self.input(Input::CloseNormalTabs);
    }

    /// Brings back the tab that was closed last, or the tabs that were closed together.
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

    /// Changes what is blocked on the site in the active tab.
    pub fn set_shields(&self, choices: ShieldChoices) {
        self.input(Input::SetShields(choices));
    }

    /// The site in the active tab follows the general settings again.
    pub fn reset_shields(&self) {
        self.input(Input::ResetShields);
    }

    /// Whom the page in the active tab wanted to reach but could not, most often first.
    pub fn blocked_on_page(&self) -> Vec<BlockedHost> {
        let (reply, answer) = std::sync::mpsc::channel();
        self.input(Input::BlockedHosts(reply));
        let hosts = answer.recv_timeout(ANSWER).unwrap_or_default().into_iter();
        hosts.map(|(host, count)| BlockedHost { host, count: count.into() }).collect()
    }

    /// Deletes cookies and everything else that the site in the active tab stored.
    pub fn clear_site_data(&self) {
        self.input(Input::ClearSite);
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

    /// Gives a download another name. If its file is saved already, the app has to rename
    /// that first.
    pub fn rename_download(&self, id: u64, name: String) {
        self.input(Input::RenameDownload(download_id(id), name));
    }

    /// The app copied a finished download to the shared folder, so the original can go.
    pub fn download_saved(&self, id: u64, public_uri: String) {
        self.input(Input::DownloadSaved(download_id(id), public_uri));
    }

    /// Android needs memory, so tabs in the background give up their pages.
    pub fn trim_memory(&self, critical: bool) {
        self.input(Input::TrimMemory(if critical {
            MemoryPressure::Critical
        } else {
            MemoryPressure::Moderate
        }));
    }

    pub fn settings(&self) -> Settings {
        (&self.services.config()).into()
    }

    pub fn update_settings(&self, settings: Settings) -> Result<(), BrowserError> {
        let before = self.services.config();
        self.services.change_config(|config| Ok(settings.apply_to(config)))?;
        self.input(Input::ConfigChanged);
        self.run_diagnostic_server();
        let after = self.services.config();
        let lists_changed =
            self.services.filters.choose(&after.disabled_lists, &after.custom_lists);
        if (lists_changed || before.block_annoyances != after.block_annoyances)
            && let Some(network) = &self.network
        {
            // The rules on the device at once, and the missing list when it arrives.
            let services = self.services.clone();
            network.spawn(async move {
                services.install_filters().await;
                if let Err(error) = services.update_filters(false).await {
                    tracing::warn!(%error, "could not load the new filter lists");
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

    /// Goes to a site step by step, to find out what keeps its pages from loading.
    pub fn check_connection(&self, address: String) -> Result<Vec<CheckStep>, BrowserError> {
        let invalid = || BrowserError::Invalid("This is not the address of a site.".to_owned());
        let address = address.trim();
        let address =
            if address.contains("://") { address.to_owned() } else { format!("https://{address}") };
        let url = Url::parse(&address).map_err(|_| invalid())?;
        if !matches!(url.scheme(), "http" | "https") || url.host().is_none() {
            return Err(invalid());
        }
        let network = self.network.as_ref().ok_or_else(invalid)?;
        let tls = browser_net::tls_config([])
            .map_err(|error| BrowserError::Network(error.to_string()))?;
        let steps = network.block_on(probe::check(&url, &self.services.resolver, tls));
        Ok(steps.into_iter().map(Into::into).collect())
    }

    pub fn performance(&self) -> Performance {
        self.clock().performance(&self.services)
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

    pub(crate) fn input(&self, input: Input) {
        // Fails only if the engine died, which the listener was already told.
        let _ = self.inputs.send(input);
    }

    fn judge_one(&self, request: &PageRequest) -> Verdict {
        let Some(info) = request.info() else { return Verdict::Allow };
        let decision = self.services.policy.decide(&info);
        if let (Decision::Upgrade(url), ResourceKind::Document) = (&decision, info.kind) {
            self.services.note_upgrade(url);
        }
        let (verdict, reason) = carry_out(decision, &info);
        let Some(reason) = reason else { return verdict };
        let tab = request.tab.map(TabId);
        if let (Some(tab), ResourceKind::Document) = (tab, info.kind) {
            let event = PageEvent::Refused { url: info.url.into(), error: refusal(&reason) };
            self.input(Input::Engine(EngineEvent::Page { tab, event }));
        } else {
            let is_ad = matches!(reason, BlockReason::Filter(_) | BlockReason::BlockedHost(_));
            let (url, reason) = (info.url, reason.to_string());
            self.input(Input::Engine(EngineEvent::RequestBlocked { tab, url, reason, is_ad }));
        }
        verdict
    }
}

impl Drop for Browser {
    fn drop(&mut self) {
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
    pub(crate) fn performance(self, services: &Services) -> Performance {
        let startup = services.first_paint.get().map(|at| {
            let time = at.duration_since(self.created) + self.since_launch;
            time.as_millis().try_into().unwrap_or(u32::MAX)
        });
        Performance {
            startup_millis: startup,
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
