//! Connects the browser model, the engine and the user interface.
//!
//! One task owns the session. User actions, engine events and news about downloads
//! arrive through the same queue, so they are handled strictly in order and nothing
//! needs a lock.

use std::collections::{HashMap, HashSet};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::pin::pin;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::Sender as Reply;
use std::task::Poll;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use browser_core::{
    AppFacts, BrowserConfig, BrowserEvent, ConfigError, DownloadId, EngineEvent as PageEvent,
    EventBus, GroupId, HOME, HistoryEntry, LaunchGuard, LoadError, MemoryPressure, Navigation,
    NetworkFacts, PageLoad, PageView, Security, SessionError, SessionManager, SessionSnapshot, Tab,
    TabId, TabIdAllocator, TabInput, TabState, Theme, Url, classify, error_report, resolve_input,
    site_of,
};
use browser_engine::{EngineCommand, EngineEvent, EngineHandle, EngineSettings, PageOptions};
use browser_reader::ReaderTheme;
use tokio::runtime::Handle;
use tokio::sync::broadcast;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, WeakUnboundedSender};
use tokio::sync::watch;
use tokio::time::{Instant, sleep_until};

use crate::downloads::{Body, Downloads, Report, Request};
use crate::notify::{Notice, notify};
use crate::prompts::{Prompts, Resolution};
use crate::services::Services;
use crate::types::{
    BrowserListener, BrowserState, ClearOptions, ClosedTab, DownloadInfo, FindState, InternalPage,
    PromptAnswer, ShieldChoices, TabGroup, TabHistoryEntry, TabInfo, TabSummary,
};

/// How long to collect changes before writing the session to disk.
const SAVE_DELAY: Duration = Duration::from_secs(2);
const THUMBNAIL_WIDTH: u32 = 360;
/// How often to look at pages that are loading, so that no wait goes unnoticed.
const TICK: Duration = Duration::from_millis(500);
/// How long the user can still go back to a site before it is forgotten.
const FORGET_DELAY: Duration = Duration::from_secs(30);
const MAX_ASKED_DOWNLOADS: usize = 5;
const NO_OTHER_APPS: &str = "This link belongs to another app. The settings keep it from opening.";
/// What the user hears after a panic.
const CONTAINED: &str = "Something inside the browser went wrong. You can go on using it.";
/// Typed by the user, these show what happens when something goes wrong inside.
const PANIC_TEST: &str = "about:crash-rust";
const ENGINE_FAILURE_TEST: &str = "about:crash-engine";

#[derive(Debug)]
pub(crate) enum Input {
    Open(String),
    OpenInTab {
        text: String,
        private: bool,
        background: bool,
    },
    /// A link on the active page.
    OpenLink {
        url: String,
        background: bool,
    },
    SearchWith {
        engine: String,
        text: String,
    },
    NewTab {
        private: bool,
    },
    Reload,
    Stop,
    Back,
    Forward,
    GoBy(i32),
    TabHistory(Reply<Vec<TabHistoryEntry>>),
    Home,
    Activate(TabId),
    Switch {
        forward: bool,
    },
    Close(TabId),
    CloseActiveTab,
    ClosePrivateTabs,
    CloseNormalTabs,
    UndoClose,
    ClosedTabs(Reply<Vec<ClosedTab>>),
    /// Opens a closed or archived tab again.
    Reopen(TabId),
    ForgetClosedTabs,
    CreateGroup {
        tabs: Vec<TabId>,
        name: String,
        color: Option<u8>,
    },
    AddToGroup {
        tab: TabId,
        group: GroupId,
    },
    LeaveGroup(TabId),
    ChangeGroup {
        group: GroupId,
        name: String,
        color: u8,
    },
    NewTabInGroup(GroupId),
    CloseGroup(GroupId),
    DissolveGroup(GroupId),
    /// The user leaves for good. The answer comes when everything is saved.
    Exit(Reply<()>),
    UpdateThumbnail,
    ThumbnailReady(TabId, Vec<u8>),
    SetVisible(bool),
    ClearData(ClearOptions),
    Burn,
    BurnPrivate,
    /// Something was deleted, as the message says.
    Deleted(String),
    ConfigChanged,
    /// Pages look different when they are loaded again.
    PageLookChanged,
    /// Bookmarks changed.
    LibraryChanged,
    SetZoom(u32),
    SetDesktopMode(bool),
    SetShield(bool),
    SetShields(ShieldChoices),
    /// The site in the active tab follows the general settings again.
    ResetShields,
    /// Whom the page in the active tab wanted to reach, and how often.
    BlockedHosts(Reply<Vec<(String, u32)>>),
    /// Deletes what the site in the active tab stored.
    ClearSite,
    /// Deletes what these hosts stored, unless a tab shows their site again.
    ForgetSite(String),
    SiteCleared {
        host: String,
        done: bool,
    },
    ToggleReader,
    PageRead {
        tab: TabId,
        url: Url,
        html: String,
    },
    ReaderReady {
        tab: TabId,
        url: Url,
        html: Result<String, String>,
    },
    SavePage,
    /// Loads the page that failed without encryption.
    GoInsecure,
    SetNetwork(NetworkFacts),
    ErrorReport(AppFacts, Reply<String>),
    PageCaptured {
        page: CapturedPage,
        html: Option<String>,
    },
    /// The title of a page that was saved, or why it was not.
    PageSaved(Result<String, String>),
    OpenSaved(i64),
    SavedRead(Result<(Url, String), String>),
    Find(String),
    FindNext {
        forward: bool,
    },
    AnswerPrompt(u64, PromptAnswer),
    StartDownload(String),
    PauseDownload(DownloadId),
    ResumeDownload(DownloadId),
    RemoveDownload(DownloadId),
    RenameDownload(DownloadId, String),
    DownloadSaved(DownloadId, String),
    /// With the number of the attempt that it is from.
    Download(DownloadId, u64, Report),
    TrimMemory(MemoryPressure),
    Engine(EngineEvent),
}

/// A page on its way to being saved.
#[derive(Clone, Debug)]
pub(crate) struct CapturedPage {
    url: Url,
    title: String,
}

pub(crate) struct Controller {
    services: Arc<Services>,
    data_dir: PathBuf,
    launch: LaunchGuard,
    bus: EventBus,
    session: SessionManager,
}

/// What the controller works with once the engine runs.
pub(crate) struct Environment {
    pub engine: EngineHandle,
    pub network: Handle,
    pub inputs: UnboundedSender<Input>,
    pub listener: Arc<dyn BrowserListener>,
}

impl Controller {
    pub fn new(services: Arc<Services>, data_dir: PathBuf, launch: LaunchGuard) -> Self {
        let bus = EventBus::default();
        let session = SessionManager::new(bus.clone());
        Self { services, data_dir, launch, session, bus }
    }

    pub fn tab_ids(&self) -> TabIdAllocator {
        self.session.id_allocator()
    }

    /// Starts the tasks. The one that owns the session ends, after saving it, when
    /// nothing is left that could send any input.
    pub fn spawn(
        self,
        runtime: &Handle,
        environment: Environment,
        inputs: UnboundedReceiver<Input>,
    ) -> Result<(), ConfigError> {
        let Self { services, data_dir, launch, bus, session } = self;
        let Environment { engine, network, inputs: sender, listener } = environment;
        let config = services.config();
        let homepage = config.homepage_url()?;
        let inputs_sender = sender.downgrade();
        let downloads = Downloads::new(
            bus.clone(),
            services.clone(),
            engine.clone(),
            network.clone(),
            inputs_sender.clone(),
            data_dir.join("downloads"),
        );
        let (state, state_receiver) = watch::channel(BrowserState::default());
        let infos = downloads.infos();
        let (download_list, list_receiver) = watch::channel(infos);
        let (notices, notice_receiver) = tokio::sync::mpsc::unbounded_channel();
        runtime.spawn(notify(
            bus.subscribe(),
            state_receiver,
            list_receiver,
            notice_receiver,
            listener,
        ));
        let changes = bus.subscribe();
        let running = Running {
            services,
            session,
            launch,
            session_path: data_dir.join("session.json"),
            bus,
            changes,
            config,
            homepage,
            engine,
            network,
            inputs: inputs_sender,
            downloads,
            prompts: Prompts::default(),
            asked_downloads: HashMap::new(),
            visited_sites: HashMap::new(),
            hidden_since: None,
            fresh_tab: None,
            state,
            download_list,
            notices,
            pages: HashMap::new(),
            created: Instant::now(),
            tick_at: None,
            online: NetworkFacts { connected: true, ..Default::default() },
            visible: false,
            save_at: None,
            finding: false,
            find: None,
            page: PageFacts::default(),
            configured: None,
        };
        runtime.spawn(running.run(inputs));
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum WayBack {
    /// From the start page to the page under it.
    Uncover,
    /// From an error to the page that was there before.
    DismissError,
    Engine,
    /// To the tab that opened this one.
    Close,
    StartPage,
}

/// What storage says about the address in the active tab.
#[derive(Default)]
struct PageFacts {
    /// The address and whether the tab is private. `None` to look again.
    of: Option<(Option<Url>, bool)>,
    shield_enabled: bool,
    shields: Option<ShieldChoices>,
    bookmarked: bool,
}

struct Running {
    services: Arc<Services>,
    session: SessionManager,
    launch: LaunchGuard,
    session_path: PathBuf,
    bus: EventBus,
    /// Tells what an input changed.
    changes: broadcast::Receiver<BrowserEvent>,
    config: BrowserConfig,
    homepage: Url,
    engine: EngineHandle,
    network: Handle,
    /// Weak, because the queue should close when everyone else is gone.
    inputs: WeakUnboundedSender<Input>,
    downloads: Downloads,
    prompts: Prompts,
    /// Downloads that wait for a name and a folder, by the number of the question.
    asked_downloads: HashMap<u64, Request>,
    /// Every host that normal tabs showed, by the site it belongs to. Only kept while the
    /// user wants closed sites to be forgotten.
    visited_sites: HashMap<String, HashSet<String>>,
    /// When the user left the app. Not an `Instant`, which stands still while the phone
    /// sleeps.
    hidden_since: Option<SystemTime>,
    /// The start page that opened because the user was away for long.
    fresh_tab: Option<TabId>,
    state: watch::Sender<BrowserState>,
    download_list: watch::Sender<Vec<DownloadInfo>>,
    notices: UnboundedSender<Notice>,
    /// How the load of each tab's page goes on. Only for tabs that have a page.
    pages: HashMap<TabId, PageLoad>,
    created: Instant,
    /// When to look at the pages that are loading.
    tick_at: Option<Instant>,
    online: NetworkFacts,
    visible: bool,
    save_at: Option<Instant>,
    /// Whether the user is searching the page. Results may still arrive after that.
    finding: bool,
    find: Option<FindState>,
    page: PageFacts,
    /// What the engine was last told, to leave it alone if nothing changed.
    configured: Option<EngineSettings>,
}

impl Running {
    async fn run(mut self, mut inputs: UnboundedReceiver<Input>) {
        self.configure_engine();
        self.session.set_inherit_groups(self.config.links_stay_in_group);
        self.restore();
        self.archive_old_tabs();
        if self.config.forget_sites && self.session.tabs().is_empty() {
            // Whatever is left belongs to sites that are closed.
            let reply = Box::new(|_| {});
            self.send(EngineCommand::ClearBrowsingData { sites: true, cache: false, reply });
        }
        if self.launch.is_crash_loop()
            && let Some(tab) = self.session.active_id()
        {
            // Whatever is open there may be what brings the browser down.
            let _ = self.session.set_home(tab, true);
            self.message("The browser closed unexpectedly, so your last page was not opened.");
        }
        self.show_active_tab();
        self.react().await;
        self.publish_state();

        loop {
            let (save_at, tick_at) = (self.save_at, self.tick_at);
            tokio::select! {
                input = inputs.recv() => match input {
                    Some(input) => {
                        if !self.handle_safely(input).await {
                            self.message(CONTAINED);
                        }
                    },
                    None => return self.save(),
                },
                () = sleep_until(tick_at.unwrap_or_else(Instant::now)), if tick_at.is_some() => {
                    self.tick();
                    self.publish_state();
                },
                () = sleep_until(save_at.unwrap_or_else(Instant::now)), if save_at.is_some() => {
                    self.save();
                },
            }
        }
    }

    /// Returns whether everything went well. Every change of the state is complete before
    /// anything can panic, so the browser is still usable after a bug.
    async fn handle_safely(&mut self, input: Input) -> bool {
        let mut work = pin!(async {
            self.handle(input).await;
            self.react().await;
            self.publish_state();
        });
        std::future::poll_fn(|context| {
            match catch_unwind(AssertUnwindSafe(|| work.as_mut().poll(context))) {
                Ok(progress) => progress.map(|()| true),
                Err(_) => Poll::Ready(false),
            }
        })
        .await
    }

    fn now(&self) -> u64 {
        self.created.elapsed().as_millis().try_into().unwrap_or(u64::MAX)
    }

    fn configure_engine(&mut self) {
        let config = &self.config;
        let dark = match config.theme {
            _ if config.force_dark => Some(true),
            Theme::System => None,
            Theme::Light => Some(false),
            Theme::Dark | Theme::Amoled => Some(true),
        };
        let settings = EngineSettings {
            doh: config.doh_mode,
            doh_endpoint: config.doh_endpoint.clone(),
            global_privacy_control: config.global_privacy_control,
            dark,
            console: config.developer_tools,
            block_fingerprinting: config.block_fingerprinting,
            exact_sites: self.services.exact_sites(),
            background_playback: config.background_playback,
            cookies: config.block_cookies,
            block_popups: config.block_popups,
            force_zoom: config.force_zoom,
            protected_media: config.protected_media,
            pages: self.services.page_rules(config),
        };
        if self.configured.as_ref() != Some(&settings) {
            self.send(EngineCommand::Configure(settings.clone()));
            self.configured = Some(settings);
        }
    }

    fn restore(&mut self) {
        if !self.config.restore_session {
            return;
        }
        let saved = SessionSnapshot::load(&self.session_path).unwrap_or_else(|error| {
            tracing::error!(%error, "could not restore the previous session");
            None
        });
        for (tab, url) in saved.map(|saved| self.session.restore(saved)).unwrap_or_default() {
            if self.services.thumbnails.restore(tab, &url) {
                let _ = self.session.thumbnail_updated(tab);
            }
        }
    }

    async fn handle(&mut self, input: Input) {
        match input {
            Input::Open(text) => {
                let private = self.session.active().is_some_and(Tab::is_private);
                if let Some(url) = self.resolve(&text, private) {
                    self.navigate(url);
                }
            }
            Input::OpenInTab { text, private, background } => {
                self.open_in_tab(&text, private, background);
            }
            Input::NewTab { private } => {
                self.leave_active_tab();
                self.open_tab(private, true);
                self.show_active_tab();
            }
            Input::OpenLink { url, background } => self.open_link(&url, background),
            Input::SearchWith { engine, text } => self.search_with(&engine, &text),
            Input::Home => self.go_home(),
            Input::Reload => self.reload(),
            Input::Stop => {
                if let Some(tab) = self.session.active_id() {
                    self.stop(tab);
                    self.follow_page(tab);
                }
            }
            Input::Back => self.go_back(),
            Input::Forward => self.go_forward(),
            Input::GoBy(steps) => self.go_by(steps),
            Input::TabHistory(reply) => {
                let _ = reply.send(self.tab_history());
            }
            Input::Activate(tab) => {
                self.leave_active_tab();
                if self.session.activate(tab).is_ok() {
                    self.show_active_tab();
                }
            }
            Input::Switch { forward } => {
                self.leave_active_tab();
                if self.session.switch(forward).is_some() {
                    self.show_active_tab();
                }
            }
            Input::Close(tab) => self.close(tab),
            Input::CloseActiveTab => {
                if let Some(tab) = self.session.active_id() {
                    self.close(tab);
                }
            }
            Input::ClosePrivateTabs => self.close_all(Tab::is_private),
            Input::CloseNormalTabs => self.close_all(|tab| !tab.is_private()),
            Input::ClosedTabs(reply) => {
                let info = |tab: &Tab, archived| {
                    let url = tab.url()?.to_string();
                    let title = tab.title().map(str::to_owned);
                    Some(ClosedTab { id: tab.id().0, title, url, archived })
                };
                let closed = self.session.closed_tabs().filter_map(|tab| info(tab, false));
                let archived = self.session.archived_tabs().filter_map(|tab| info(tab, true));
                let _ = reply.send(closed.chain(archived).collect());
            }
            Input::Reopen(tab) => {
                self.leave_active_tab();
                if self.session.reopen(tab).is_some() {
                    self.show_active_tab();
                    self.save_soon();
                }
            }
            Input::ForgetClosedTabs => {
                self.session.forget_closed_tabs();
                self.save_soon();
            }
            Input::CreateGroup { tabs, name, color } => {
                let created = self.session.create_group(&tabs, &name, color).map(|_| ());
                self.after_grouping(created);
            }
            Input::AddToGroup { tab, group } => {
                let added = self.session.add_to_group(tab, group);
                self.after_grouping(added);
            }
            Input::LeaveGroup(tab) => {
                let left = self.session.remove_from_group(tab);
                self.after_grouping(left);
            }
            Input::ChangeGroup { group, name, color } => {
                let changed = self.session.change_group(group, &name, color);
                self.after_grouping(changed);
            }
            Input::NewTabInGroup(group) => {
                let Some(private) = self.session.tabs_in(group).next().map(Tab::is_private) else {
                    return;
                };
                self.leave_active_tab();
                let tab = self.open_tab(private, true);
                let added = self.session.add_to_group(tab, group);
                self.after_grouping(added);
                self.show_active_tab();
            }
            Input::CloseGroup(group) => self.close_all(|tab| tab.group() == Some(group)),
            Input::DissolveGroup(group) => {
                let tabs: Vec<_> = self.session.tabs_in(group).map(Tab::id).collect();
                for tab in tabs {
                    let left = self.session.remove_from_group(tab);
                    self.after_grouping(left);
                }
            }
            Input::Exit(reply) => {
                self.exit().await;
                let _ = reply.send(());
            }
            Input::UndoClose => {
                self.leave_active_tab();
                if self.session.undo_close().is_some() {
                    self.show_active_tab();
                    self.save_soon();
                }
            }
            Input::UpdateThumbnail => self.leave_active_tab(),
            Input::ThumbnailReady(id, jpeg) => {
                if let Some(tab) = find_tab(&self.session, id) {
                    self.services.thumbnails.put(tab, jpeg);
                    let _ = self.session.thumbnail_updated(id);
                }
            }
            Input::SetVisible(visible) => {
                self.send(EngineCommand::SetVisible(visible));
                self.visible = visible;
                if visible {
                    self.archive_old_tabs();
                    self.start_afresh();
                    self.launch.enter();
                    // Android may have ended the page meanwhile.
                    if self.session.active().is_some_and(Tab::is_hibernated) {
                        self.show_active_tab();
                    }
                } else {
                    self.launch.leave();
                    self.hidden_since = Some(SystemTime::now());
                    // There may be no other chance for the sites that were just closed.
                    self.forget_closed_sites();
                    // Android may kill a background app without further notice.
                    self.save();
                }
            }
            Input::ClearData(options) => {
                self.clear_data(options, "The selected data was deleted.").await;
            }
            Input::Burn => self.burn().await,
            Input::BurnPrivate => {
                self.close_all(Tab::is_private);
                self.message("Private tabs and everything they stored are gone.");
            }
            Input::Deleted(message) => self.message(message),
            Input::PageLookChanged => self.reload_if_shown(),
            Input::ConfigChanged => self.config_changed().await,
            Input::LibraryChanged => self.page.of = None,
            Input::SetZoom(percent) => {
                let Some((tab, _)) = self.change_site(|site| site.zoom_percent = Some(percent))
                else {
                    return;
                };
                let _ = self.session.set_zoom_percent(tab, percent);
                let zoom = self.options(tab).zoom;
                self.send(EngineCommand::SetZoom { tab, zoom });
            }
            Input::SetDesktopMode(enabled) => {
                if let Some((tab, _)) = self.change_site(|site| site.desktop_mode = enabled) {
                    self.set_desktop_mode(tab, enabled);
                }
            }
            Input::SetShield(enabled) => {
                self.change_shields(|site, _| site.shield_exempt = !enabled);
            }
            Input::SetShields(choices) => {
                self.change_shields(|site, config| choices.apply_to(site, config));
            }
            Input::ResetShields => self.change_shields(|site, _| {
                *site = browser_storage::SiteSettings {
                    desktop_mode: site.desktop_mode,
                    zoom_percent: site.zoom_percent,
                    ..Default::default()
                };
            }),
            Input::BlockedHosts(reply) => {
                let hosts = self.session.active().map(Tab::blocked_hosts);
                let _ = reply.send(hosts.unwrap_or_default());
            }
            Input::ClearSite => self.clear_site(),
            Input::ForgetSite(site) => self.forget_site(&site),
            Input::SiteCleared { host, done: true } => {
                self.message(format!("What {host} stored on this phone is gone."));
                self.reload();
            }
            Input::SiteCleared { host, done: false } => {
                self.message(format!("What {host} stored could not be deleted."));
            }
            Input::ToggleReader => self.toggle_reader(),
            Input::GoInsecure => self.go_insecure(),
            Input::SetNetwork(network) => {
                for page in self.pages.values_mut() {
                    page.set_online(network.connected);
                }
                if network != self.online {
                    // The answers of the old network need not be right in the new one.
                    self.services.resolver.clear_cache();
                }
                self.online = network;
            }
            Input::ErrorReport(app, reply) => {
                let _ = reply.send(self.error_report(&app));
            }
            Input::PageRead { tab, url, html } => self.render_article(tab, url, html),
            Input::ReaderReady { tab, url, html } => self.show_article(tab, &url, html),
            Input::SavePage => self.capture_page(),
            Input::PageCaptured { page, html } => self.save_page(page, html),
            Input::PageSaved(Ok(title)) => {
                self.message(format!("Saved for offline reading: {title}"));
            }
            Input::PageSaved(Err(reason)) => self.message(reason),
            Input::OpenSaved(id) => {
                let (services, inputs) = (self.services.clone(), self.inputs.clone());
                self.network.spawn_blocking(move || {
                    let page = services.saved.open(id).map_err(|error| error.to_string());
                    let page = page.and_then(|(page, html)| {
                        let url = Url::parse(&page.url).map_err(|error| error.to_string())?;
                        Ok((url, html))
                    });
                    if let Some(inputs) = inputs.upgrade() {
                        let _ = inputs.send(Input::SavedRead(page));
                    }
                });
            }
            Input::SavedRead(Ok((url, html))) => self.show_saved(url, html),
            Input::SavedRead(Err(reason)) => self.message(reason),
            Input::Find(text) => {
                self.find = None;
                self.finding = !text.is_empty();
                self.send(EngineCommand::Find(text));
            }
            Input::FindNext { forward } => self.send(EngineCommand::FindNext { forward }),
            Input::AnswerPrompt(id, answer) if self.asked_downloads.contains_key(&id) => {
                self.answer_where_to_save(id, answer).await;
            }
            Input::AnswerPrompt(id, answer) => {
                if let Some(answer) = self.prompts.answer(id, answer, &self.services) {
                    self.send(EngineCommand::AnswerPrompt { id, answer });
                }
            }
            Input::StartDownload(url) => match Url::parse(&url) {
                Ok(url) => {
                    let tab = self.session.active();
                    let page = tab.and_then(Tab::url).cloned();
                    let private = tab.is_some_and(Tab::is_private);
                    let request = Request { page, private, ..Request::new(url) };
                    self.download(request).await;
                }
                Err(_) => self.message("This link has no valid address."),
            },
            Input::PauseDownload(id) => self.downloads.pause(id).await,
            Input::ResumeDownload(id) => self.downloads.resume(id).await,
            Input::RemoveDownload(id) => self.downloads.remove(id).await,
            Input::RenameDownload(id, name) => self.downloads.rename(id, &name),
            Input::DownloadSaved(id, uri) => {
                self.downloads.saved(id, uri).await;
                if !self.session.tabs().iter().any(Tab::is_private) {
                    self.downloads.end_private_session().await;
                }
            }
            Input::Download(id, attempt, report) => {
                self.downloads.report(id, attempt, report).await;
            }
            Input::TrimMemory(pressure) => {
                let tabs = self.session.for_pressure(pressure);
                self.hibernate(tabs);
            }
            Input::Engine(event) => self.handle_engine(event).await,
        }
    }

    async fn handle_engine(&mut self, event: EngineEvent) {
        match event {
            EngineEvent::Page { tab, event } => self.page_event(tab, event),
            EngineEvent::Visited { tab, url } => self.remember_visit(tab, &url),
            EngineEvent::HistoryChanged { tab, urls, current, title, state } => {
                let _ = self.session.set_engine_state(tab, state);
                let Some(known) = self.tab(tab) else { return };
                let left = known.history().current_index().zip(known.history().current().cloned());
                // A document of the app stands for the page in the tab.
                let shown = known.url().cloned();
                let urls = urls.into_iter().map(|url| match &shown {
                    Some(shown) if url.scheme() == "file" => shown.clone(),
                    _ => url,
                });
                self.apply(tab, TabInput::HistoryChanged { urls: urls.collect(), current });
                if let Some((index, before)) = left {
                    self.correct_title(tab, index, &before);
                }
                // The engine does not repeat the title of a page it had kept.
                if title.is_some()
                    && self.tab(tab).is_some_and(|tab| {
                        tab.title().is_none()
                            && tab.history().current().map(|entry| &entry.url) == tab.url()
                    })
                {
                    self.apply(tab, TabInput::TitleChanged(title));
                }
                self.save_soon();
            }
            EngineEvent::RequestBlocked { tab, url, reason, is_ad } => {
                if let Some(id) = tab {
                    let host = url.host_str().unwrap_or_default();
                    let _ = self.session.count_blocked_request(id, host);
                    if is_ad && self.tab(id).is_some_and(|tab| !tab.is_private()) {
                        self.services.count_blocked();
                    }
                }
                self.bus.publish(BrowserEvent::RequestBlocked { tab, url, reason });
            }
            EngineEvent::PopupOpened { tab, opener, url } => {
                self.leave_active_tab();
                self.session.adopt_popup(tab, opener);
                let now = self.now();
                let page = self.page(tab);
                match url {
                    Some(url) => page.request(url.as_str(), now),
                    None => page.show("about:blank"),
                }
                self.follow_page(tab);
                self.activate_in_engine();
            }
            EngineEvent::CloseRequested { tab } => self.close(tab),
            EngineEvent::Console { tab, level, message } => {
                if self.tab(tab).is_some_and(|tab| !tab.is_private()) {
                    self.services.console.add(level.into(), message);
                }
            }
            EngineEvent::Prompt { tab, id, prompt } => {
                let Some(tab) = find_tab(&self.session, tab) else { return };
                match self.prompts.ask(tab, id, prompt, &self.services, &self.config) {
                    Resolution::Ask(prompt) => self.notice(Notice::Prompt(prompt)),
                    Resolution::Known(answer) => {
                        self.send(EngineCommand::AnswerPrompt { id, answer });
                    }
                }
            }
            EngineEvent::PromptDismissed { id } => {
                self.prompts.forget(id);
                self.notice(Notice::PromptDismissed(id));
            }
            EngineEvent::ForeignLink { tab, url, is_wanted } => match classify(&url) {
                // Ads like to lead to an app store. Payments may take a while to get ready.
                _ if !is_wanted && !is_payment(&url) => {}
                Navigation::Web => {}
                Navigation::Refused => self.message("This link cannot be opened."),
                Navigation::External(link) => {
                    let Some(tab) = find_tab(&self.session, tab) else { return };
                    if !self.config.open_external_apps {
                        return match link.fallback {
                            Some(page) => self.load(tab.id(), page),
                            None => self.message(NO_OTHER_APPS),
                        };
                    }
                    if let Some(prompt) = self.prompts.offer(tab, &link) {
                        self.notice(Notice::Prompt(prompt));
                    }
                }
            },
            EngineEvent::DownloadRequested { tab: id, url, file_name, mime, total, tag, body } => {
                let Some(tab) = self.tab(id) else {
                    if let Some(body) = body {
                        self.send(EngineCommand::DropBody(body));
                    }
                    return;
                };
                let (page, private) = (tab.url().cloned(), tab.is_private());
                let file_name = Some(file_name);
                let body = body.map(|id| Body { id, total, tag });
                self.page_event(id, PageEvent::Download);
                let request = Request { file_name, mime, page, private, body, ..Request::new(url) };
                self.download(request).await;
            }
            EngineEvent::Received { body, bytes } => self.downloads.received(body, bytes),
            EngineEvent::FindResult { tab, current, total } => {
                if self.finding && self.session.active_id() == Some(tab) {
                    self.find = Some(FindState { current, total });
                }
            }
            EngineEvent::Failed { reason } => {
                self.bus.publish(BrowserEvent::EngineFailed { reason });
            }
        }
    }

    /// Does what follows from the changes that an input made.
    async fn react(&mut self) {
        let (mut downloads_changed, mut private_ended) = (false, false);
        let mut sites_changed = false;
        loop {
            match self.changes.try_recv() {
                Ok(BrowserEvent::ActiveTabChanged(_)) => {
                    self.find = None;
                    if let Some(id) = self.prompts.withdraw_offer() {
                        self.notice(Notice::PromptDismissed(id));
                    }
                }
                Ok(BrowserEvent::UrlChanged { tab, .. }) => {
                    if self.session.active_id() == Some(tab) {
                        self.find = None;
                    }
                    sites_changed = true;
                }
                Ok(BrowserEvent::TabClosed(_) | BrowserEvent::TabOpened(_)) => {
                    sites_changed = true;
                }
                Ok(BrowserEvent::PrivateSessionEnded) => private_ended = true,
                Ok(BrowserEvent::DownloadChanged(_) | BrowserEvent::DownloadRemoved(_)) => {
                    downloads_changed = true;
                }
                Ok(_) => {}
                Err(broadcast::error::TryRecvError::Lagged(_)) => {
                    (downloads_changed, private_ended) = (true, true);
                }
                Err(_) => break,
            }
        }
        // Another one may have been opened since.
        if private_ended && !self.session.tabs().iter().any(Tab::is_private) {
            self.send(EngineCommand::ClearPrivateData);
            self.services.end_private_session();
            self.drop_questions_about_private_downloads();
            self.services.thumbnails.keep_only(self.session.tabs());
            self.downloads.end_private_session().await;
            downloads_changed = true;
        }
        if downloads_changed {
            self.download_list.send_replace(self.downloads.infos());
        }
        if sites_changed && self.config.forget_sites {
            self.follow_sites();
        }
        let max_live = usize::try_from(self.config.max_live_tabs).unwrap_or(usize::MAX);
        let tabs = self.session.to_hibernate(max_live);
        self.hibernate(tabs);
    }

    fn tab(&self, id: TabId) -> Option<&Tab> {
        find_tab(&self.session, id)
    }

    fn page(&mut self, tab: TabId) -> &mut PageLoad {
        let online = self.online.connected;
        self.pages.entry(tab).or_insert_with(|| {
            let mut page = PageLoad::default();
            page.set_online(online);
            page
        })
    }

    fn view(&self, tab: TabId) -> Option<PageView> {
        Some(self.pages.get(&tab)?.view(self.now()))
    }

    fn page_event(&mut self, tab: TabId, event: PageEvent) {
        let Some(known) = self.tab(tab) else { return };
        // The connection says nothing about a document that did not come through it.
        let is_ours = known.details().reader_active || known.details().offline;
        let now = self.now();
        let view = self.page(tab).handle(event.clone(), now);
        if view.stop_engine {
            self.send(EngineCommand::Stop(tab));
        }
        match &event {
            PageEvent::Crashed => return self.page_crashed(tab, "The page crashed", true),
            PageEvent::Killed => {
                return self.page_crashed(tab, "Android ended the page", self.visible);
            }
            _ if view.home => return self.leave_empty_tab(tab),
            PageEvent::Title(title) => {
                let title = title.clone().filter(|title| !title.is_empty());
                if let Some(title) = &title {
                    self.remember_title(tab, title);
                }
                self.apply(tab, TabInput::TitleChanged(title));
                self.save_soon();
            }
            _ => {}
        }
        self.follow_page(tab);
        match event {
            PageEvent::Location { .. } => self.follow_site(tab),
            PageEvent::Painted => {
                self.services.first_paint.get_or_init(std::time::Instant::now);
                self.apply(tab, TabInput::HeadParsed);
            }
            PageEvent::Security { secure } if !is_ours => {
                let security = if secure { Security::Secure } else { Security::Insecure };
                let _ = self.session.set_security(tab, security);
            }
            PageEvent::Failed { error: LoadError::BadCertificate, .. } => {
                let _ = self.session.set_security(tab, Security::CertificateError);
            }
            // A wrong certificate can also mean that somebody is in between.
            PageEvent::Failed { error, .. }
                if error.may_be_encryption() && !self.config.https_strict =>
            {
                self.fall_back_to_http(tab);
            }
            _ => {}
        }
    }

    /// Brings a tab in line with how the load of its page goes on.
    fn follow_page(&mut self, tab: TabId) {
        let Some(view) = self.view(tab) else { return };
        self.tick_at = self.tick_at.or_else(|| view.ticking.then(|| Instant::now() + TICK));
        let Some(known) = self.tab(tab) else { return };
        let is_loading = known.is_loading();
        let moved = Url::parse(&view.url).ok().filter(|url| known.url() != Some(url));
        if view.loading && !is_loading {
            self.apply(tab, TabInput::LoadStarted);
        }
        if let Some(url) = moved {
            self.apply(tab, TabInput::UrlChanged(url));
            if view.loading {
                self.apply(tab, TabInput::TitleChanged(None));
            }
        }
        if !view.loading && is_loading {
            self.apply(tab, TabInput::LoadFinished);
            // The engine does not repeat what it said about a page that simply stays.
            let web = view.url.starts_with("http") && view.error.is_none();
            let Some(details) = self.tab(tab).map(Tab::details) else { return };
            if web
                && details.security == Security::None
                && !details.reader_active
                && !details.offline
            {
                let security = if view.secure { Security::Secure } else { Security::Insecure };
                let _ = self.session.set_security(tab, security);
            }
        }
    }

    fn tick(&mut self) {
        self.tick_at = None;
        let loading = self.pages.iter().filter(|(_, page)| page.view(0).ticking);
        for tab in loading.map(|(tab, _)| *tab).collect::<Vec<_>>() {
            self.page_event(tab, PageEvent::Tick);
        }
    }

    /// The tab was only there for something that turned out to be no page.
    fn leave_empty_tab(&mut self, tab: TabId) {
        if self.tab(tab).is_some_and(|tab| self.has_opener(tab)) {
            return self.close(tab);
        }
        self.drop_page(tab);
        let _ = self.session.reset(tab);
        if self.session.active_id() == Some(tab) {
            self.activate_in_engine();
        }
    }

    fn drop_page(&mut self, tab: TabId) {
        self.pages.remove(&tab);
        self.send(EngineCommand::CloseTab(tab));
    }

    fn stop(&mut self, tab: TabId) {
        self.page(tab).stop();
        self.send(EngineCommand::Stop(tab));
    }

    fn go_insecure(&mut self) {
        let Some(tab) = self.session.active() else { return };
        let (id, Some(mut url)) = (tab.id(), tab.url().cloned()) else { return };
        if url.set_scheme("http").is_err() {
            return;
        }
        if let Some(host) = url.host_str() {
            self.services.policy.allow_insecure(host);
        }
        self.load(id, url);
    }

    /// The page was only encrypted because the browser wanted that, and its site has nothing
    /// to offer there.
    fn fall_back_to_http(&mut self, tab: TabId) {
        let Some(mut url) = self.tab(tab).and_then(Tab::url).cloned() else { return };
        if url.scheme() != "https"
            || !self.online.connected
            || !self.services.was_upgraded(&url)
            || url.set_scheme("http").is_err()
        {
            return;
        }
        if let Some(host) = url.host_str() {
            self.services.policy.allow_insecure(host);
        }
        self.load(tab, url);
    }

    fn error_report(&self, app: &AppFacts) -> String {
        let empty = PageLoad::default();
        let tab = self.session.active().filter(|tab| !tab.shows_home());
        let page = tab.and_then(|tab| self.pages.get(&tab.id())).unwrap_or(&empty);
        let dns = match self.config.doh_mode {
            browser_core::DohMode::Off => "the phone's own",
            browser_core::DohMode::Opportunistic => "encrypted, or else the phone's own",
            browser_core::DohMode::Strict => "encrypted only",
        };
        error_report(&page.view(self.now()), page.facts(), &self.online, dns, app)
    }

    /// The address for what the user typed, unless something else happens with it.
    fn resolve(&mut self, text: &str, private: bool) -> Option<Url> {
        match text.trim() {
            #[expect(clippy::panic, reason = "this is what the test is about")]
            PANIC_TEST => panic!("the user asked for a panic"),
            ENGINE_FAILURE_TEST => {
                let reason = "The user asked for a failure".to_owned();
                self.bus.publish(BrowserEvent::EngineFailed { reason });
                return None;
            }
            _ => {}
        }
        let typed = Url::parse(text.trim()).ok();
        if let Some(page) = typed.as_ref().and_then(InternalPage::from_address) {
            self.notice(Notice::InternalPage(page));
            return None;
        }
        if typed.is_some_and(|url| url.as_str() == HOME) {
            self.go_home();
            return None;
        }
        let url = match resolve_input(text, self.config.search_engine_for(private)) {
            Ok(url) => url,
            Err(error) => {
                self.message(error.to_string());
                return None;
            }
        };
        match classify(&url) {
            Navigation::Web => {
                // Nobody said that this one offers encryption.
                let typed = text.trim().to_ascii_lowercase();
                if url.scheme() == "https"
                    && url.host_str().is_some_and(|host| typed.starts_with(host))
                {
                    self.services.note_upgrade(&url);
                }
                Some(url)
            }
            Navigation::External(_) if !self.config.open_external_apps => {
                self.message(NO_OTHER_APPS);
                None
            }
            Navigation::External(link) => {
                let prompt = self.session.active().and_then(|tab| self.prompts.offer(tab, &link));
                if let Some(prompt) = prompt {
                    self.notice(Notice::Prompt(prompt));
                }
                None
            }
            Navigation::Refused => {
                self.message("This address cannot be opened.");
                None
            }
        }
    }

    fn open_in_tab(&mut self, text: &str, private: bool, background: bool) {
        let Some(url) = self.resolve(text, private) else { return };
        let fresh = self.fresh_tab.take().filter(|_| !private && !background);
        if fresh.is_some_and(|tab| {
            self.session.active().is_some_and(|it| it.id() == tab && it.url().is_none())
        }) {
            // The user came back for this and not for the start page.
            return self.navigate(url);
        }
        if background {
            let tab = self.open_tab(private, false);
            self.load(tab, url);
        } else {
            self.leave_active_tab();
            self.open_tab(private, true);
            self.navigate(url);
        }
    }

    fn open_link(&mut self, url: &str, background: bool) {
        let private = self.session.active().is_some_and(Tab::is_private);
        let Some(url) = self.resolve(url, private) else { return };
        let Some(opener) = self.session.active_id() else { return self.navigate(url) };
        if !background {
            self.leave_active_tab();
        }
        if let Ok(tab) = self.session.open_from(opener, !background) {
            if !background {
                self.activate_in_engine();
            }
            self.load(tab, url);
        }
    }

    fn search_with(&mut self, name: &str, text: &str) {
        let engine = self.config.known_search_engine(name);
        match engine.map(|engine| engine.search_url(text.trim())) {
            Some(Ok(url)) => self.navigate(url),
            _ => self.message("This search engine is not available."),
        }
    }

    fn go_home(&mut self) {
        if self.homepage.as_str() != HOME {
            let homepage = self.homepage.clone();
            return self.navigate(homepage);
        }
        self.leave_active_tab();
        let Some(tab) = self.session.active().filter(|tab| !tab.shows_home()) else { return };
        let id = tab.id();
        if tab.is_loading() {
            self.stop(id);
        }
        let _ = self.session.set_home(id, true);
        self.activate_in_engine();
    }

    /// Where Back leads.
    fn way_back(&self, tab: &Tab) -> Option<WayBack> {
        let details = tab.details();
        if tab.shows_home() {
            return (tab.url().is_some() && !details.home_first).then_some(WayBack::Uncover);
        }
        if self.pages.get(&tab.id()).is_some_and(PageLoad::covers_a_page) {
            Some(WayBack::DismissError)
        } else if tab.history().can_go_back() {
            Some(WayBack::Engine)
        } else if self.has_opener(tab) {
            Some(WayBack::Close)
        } else {
            (self.homepage.as_str() == HOME).then_some(WayBack::StartPage)
        }
    }

    fn go_back(&mut self) {
        let Some(tab) = self.session.active() else { return };
        let id = tab.id();
        match self.way_back(tab) {
            Some(WayBack::Uncover) => {
                let _ = self.session.set_home(id, false);
                self.show_active_tab();
            }
            Some(WayBack::DismissError) => {
                let url = self.page(id).dismiss_error();
                if let Some(url) = url.and_then(|url| Url::parse(&url).ok()) {
                    self.load_as(id, url, true);
                }
            }
            Some(WayBack::Engine) => self.send(EngineCommand::GoBack(id)),
            Some(WayBack::Close) => self.close(id),
            Some(WayBack::StartPage) => {
                self.leave_active_tab();
                if self.tab(id).is_some_and(Tab::is_loading) {
                    self.stop(id);
                    self.follow_page(id);
                }
                let _ = self.session.go_before_first_page(id);
                self.activate_in_engine();
            }
            None => {}
        }
    }

    fn go_forward(&mut self) {
        let Some(tab) = self.session.active() else { return };
        let id = tab.id();
        if tab.details().home_first {
            let _ = self.session.set_home(id, false);
            self.show_active_tab();
        } else {
            self.send(EngineCommand::GoForward(id));
        }
    }

    fn go_by(&self, steps: i32) {
        let Some(tab) = self.session.active() else { return };
        let current = tab.history().current_index().and_then(|index| i32::try_from(index).ok());
        let target = current.and_then(|current| current.checked_add(steps));
        if let Some(index) = target.and_then(|index| u32::try_from(index).ok()) {
            self.send(EngineCommand::GoTo { tab: tab.id(), index });
        }
    }

    fn has_opener(&self, tab: &Tab) -> bool {
        tab.opener().is_some_and(|opener| self.tab(opener).is_some())
    }

    fn tab_history(&self) -> Vec<TabHistoryEntry> {
        let Some(tab) = self.session.active() else { return Vec::new() };
        let history = tab.history();
        let current = history.current_index().and_then(|index| i32::try_from(index).ok());
        let entries = (0i32..).zip(history.entries()).map(|(index, entry)| TabHistoryEntry {
            title: entry.title.clone(),
            url: entry.url.to_string(),
            steps: index - current.unwrap_or(0),
        });
        let mut entries: Vec<_> = entries.collect();
        entries.reverse();
        entries
    }

    /// The first time, the page gets another chance. The second time, it is the page, and
    /// the user decides. Pages out of sight wait until they are shown.
    fn page_crashed(&mut self, tab: TabId, reason: &str, is_fault: bool) {
        if is_fault && let Err(error) = self.services.crashes.write("page", reason, "") {
            tracing::warn!(%error, "could not write a crash report");
        }
        if !is_fault || self.session.active_id() != Some(tab) {
            return self.hibernate(vec![tab]);
        }
        self.apply(tab, TabInput::Crashed(reason.to_owned()));
        if let Some((1, Some(url))) = self.tab(tab).map(|tab| (tab.crashes(), tab.url().cloned())) {
            self.load(tab, url);
        }
    }

    fn open_tab(&mut self, private: bool, activate: bool) -> TabId {
        if private { self.session.open_private(activate) } else { self.session.open(activate) }
    }

    fn navigate(&mut self, url: Url) {
        let tab = match self.session.active_id() {
            Some(tab) => tab,
            None => self.session.open(true),
        };
        let _ = self.session.set_home(tab, false);
        self.activate_in_engine();
        self.load(tab, url);
    }

    /// Loads an address, or loads it again if the tab lost its page.
    fn load(&mut self, tab: TabId, url: Url) {
        self.load_as(tab, url, false);
    }

    /// `again` is for the page that the tab is at already, which gets no second entry in
    /// the engine's history.
    fn load_as(&mut self, tab: TabId, url: Url, again: bool) {
        let Some(known) = self.tab(tab) else { return };
        let same = known.url() == Some(&url);
        // A document of the app only stood in for the page.
        let replace = again || known.details().reader_active || known.details().offline;
        // Otherwise the engine has its own history.
        let lost = !known.is_live() || known.state() == TabState::Crashed;
        let state = known.engine_state().filter(|_| same && lost).map(str::to_owned);
        let now = self.now();
        self.page(tab).request(url.as_str(), now);
        self.apply(tab, if same { TabInput::Reload } else { TabInput::Navigate(url.clone()) });
        let (zoom, desktop) = self.site_choices(tab);
        let _ = self.session.set_zoom_percent(tab, zoom);
        let _ = self.session.set_desktop_mode(tab, desktop);
        let _ = self.session.set_reader_active(tab, false);
        let options = PageOptions { replace, ..self.options(tab) };
        self.send(EngineCommand::Load { tab, url, options, state });
        self.follow_page(tab);
    }

    fn options(&self, tab: TabId) -> PageOptions {
        self.tab(tab).map_or_else(PageOptions::default, |tab| PageOptions {
            private: tab.is_private(),
            zoom: tab.details().zoom_percent as f32 / 100.0,
            desktop: tab.details().desktop_mode,
            replace: false,
        })
    }

    /// The zoom level and desktop mode for the site in a tab.
    fn site_choices(&self, tab: TabId) -> (u32, bool) {
        let settings = self
            .tab(tab)
            .and_then(|tab| Some((site_of(tab.url()?)?, tab.is_private())))
            .map(|(site, private)| self.services.site_settings(&site, private))
            .unwrap_or_default();
        (settings.zoom_percent.unwrap_or(self.config.default_zoom), settings.desktop_mode)
    }

    /// Applies the choices for a site that a page led to.
    fn follow_site(&mut self, tab: TabId) {
        let (zoom_percent, desktop) = self.site_choices(tab);
        let Some(details) = self.tab(tab).map(|tab| *tab.details()) else { return };
        if details.zoom_percent != zoom_percent {
            let _ = self.session.set_zoom_percent(tab, zoom_percent);
            let zoom = self.options(tab).zoom;
            self.send(EngineCommand::SetZoom { tab, zoom });
        }
        if details.desktop_mode != desktop {
            self.set_desktop_mode(tab, desktop);
        }
    }

    fn set_desktop_mode(&mut self, tab: TabId, enabled: bool) {
        let _ = self.session.set_desktop_mode(tab, enabled);
        self.send(EngineCommand::SetDesktopMode { tab, enabled });
        self.reload_tab(tab);
    }

    /// Changes the settings of the site in the active tab, which it returns.
    fn change_site(
        &self,
        change: impl FnOnce(&mut browser_storage::SiteSettings),
    ) -> Option<(TabId, String)> {
        let tab = self.session.active()?;
        let site = site_of(tab.url()?)?;
        self.services.change_site_settings(&site, tab.is_private(), change);
        Some((tab.id(), site))
    }

    /// Changes what is blocked on the site in the active tab, and loads it that way.
    fn change_shields(
        &mut self,
        change: impl FnOnce(&mut browser_storage::SiteSettings, &BrowserConfig),
    ) {
        let config = self.config.clone();
        if self.change_site(|site| change(site, &config)).is_none() {
            return;
        }
        self.page.of = None;
        self.configure_engine();
        // The rules against cookie notices are only in memory while some site needs them.
        if self.services.blocker.shields().wants_notices() != self.services.has_notices() {
            let (services, inputs) = (self.services.clone(), self.inputs.clone());
            self.network.spawn(async move {
                services.install_filters().await;
                if let Some(inputs) = inputs.upgrade() {
                    let _ = inputs.send(Input::PageLookChanged);
                }
            });
        }
        self.reload();
    }

    fn clear_site(&mut self) {
        let Some(host) = self.session.active().and_then(Tab::url).and_then(Url::host_str) else {
            return self.message("There is no website in this tab.");
        };
        let (host, inputs) = (host.to_owned(), self.inputs.clone());
        let name = host.clone();
        let reply = Box::new(move |result: Result<(), browser_engine::EngineError>| {
            if let Some(inputs) = inputs.upgrade() {
                let _ = inputs.send(Input::SiteCleared { host: name, done: result.is_ok() });
            }
        });
        self.send(EngineCommand::ClearSite { host, reply });
    }

    fn reload(&mut self) {
        if let Some(tab) = self.session.active_id() {
            self.reload_tab(tab);
        }
    }

    fn reload_tab(&mut self, id: TabId) {
        let Some(tab) = self.tab(id) else { return };
        let Some(url) = tab.url().cloned() else { return };
        // The engine can only reload what it shows.
        let is_shown = tab.is_live()
            && tab.state() != TabState::Crashed
            && !tab.details().reader_active
            && !tab.details().offline
            && self.view(id).is_some_and(|view| view.error.is_none());
        if !is_shown {
            return self.load(id, url);
        }
        self.apply(id, TabInput::Reload);
        let now = self.now();
        self.page(id).request(url.as_str(), now);
        self.send(EngineCommand::Reload(id));
        self.follow_page(id);
    }

    fn close(&mut self, tab: TabId) {
        if let Err(error) = self.session.close(tab) {
            tracing::debug!(%error, "nothing to close");
            return;
        }
        self.drop_page(tab);
        self.show_active_tab();
        self.save_soon();
    }

    fn close_all(&mut self, which: impl Fn(&Tab) -> bool) {
        let tabs = self.session.tabs().iter().filter(|tab| which(tab));
        let tabs: Vec<_> = tabs.map(Tab::id).collect();
        self.session.close_all(&tabs);
        for tab in tabs {
            self.drop_page(tab);
        }
        self.show_active_tab();
        self.save_soon();
    }

    /// Makes the engine show the active tab, loading it if it has no page. There is
    /// always a tab: without one, the homepage opens.
    fn show_active_tab(&mut self) {
        let Some(tab) = self.session.active() else {
            if self.homepage.as_str() == HOME {
                self.session.open(true);
                return self.activate_in_engine();
            }
            let homepage = self.homepage.clone();
            return self.navigate(homepage);
        };
        let (id, state, url) = (tab.id(), tab.state(), tab.url().cloned());
        let covered = tab.details().home;
        self.activate_in_engine();
        if let (TabState::Blank, Some(url), false) = (state, url, covered) {
            self.load(id, url);
        }
    }

    /// Takes a picture of the active tab for the tab switcher.
    fn leave_active_tab(&self) {
        let Some(tab) = self.session.active() else { return };
        if !tab.is_live()
            || tab.shows_home()
            || !matches!(tab.state(), TabState::Interactive | TabState::Complete)
        {
            return;
        }
        let (tab, inputs) = (tab.id(), self.inputs.clone());
        let reply = Box::new(move |result| match (result, inputs.upgrade()) {
            (Ok(jpeg), Some(inputs)) => drop(inputs.send(Input::ThumbnailReady(tab, jpeg))),
            (Err(error), _) => {
                let error: browser_engine::EngineError = error;
                tracing::debug!(%error, "no thumbnail");
            }
            _ => {}
        });
        self.send(EngineCommand::Thumbnail { max_width: THUMBNAIL_WIDTH, reply });
    }

    fn hibernate(&mut self, tabs: Vec<TabId>) {
        for tab in tabs {
            if self.session.hibernate(tab).is_ok() {
                self.drop_page(tab);
                self.save_soon();
            }
        }
    }

    fn activate_in_engine(&self) {
        // Under the start page, a page need not be drawn.
        let tab = self.session.active().filter(|tab| !tab.details().home);
        self.send(EngineCommand::ActivateTab(tab.map(Tab::id)));
    }

    fn toggle_reader(&mut self) {
        let Some(tab) = self.session.active() else { return };
        if tab.details().reader_active {
            return self.reload();
        }
        let (Some(url), id, inputs) = (tab.url().cloned(), tab.id(), self.inputs.clone()) else {
            return;
        };
        let reply = Box::new(move |result: Result<String, _>| {
            let Some(inputs) = inputs.upgrade() else { return };
            let _ = inputs.send(match result {
                Ok(html) => Input::PageRead { tab: id, url, html },
                Err(_) => Input::ReaderReady {
                    tab: id,
                    url,
                    html: Err("This page is too large for the reader.".to_owned()),
                },
            });
        });
        self.send(EngineCommand::ReadPage { reply });
    }

    fn capture_page(&self) {
        let Some(tab) = self.session.active().filter(|tab| !tab.shows_home()) else { return };
        if tab.is_private() {
            return self.message("Pages in private tabs are not saved, so that nothing remains.");
        }
        let Some(url) = tab.url().filter(|url| matches!(url.scheme(), "http" | "https")) else {
            return self.message("This page cannot be saved.");
        };
        let title = tab.title().unwrap_or_default().to_owned();
        let (page, inputs) = (CapturedPage { url: url.clone(), title }, self.inputs.clone());
        let reply = Box::new(move |result: Result<String, _>| {
            if let Some(inputs) = inputs.upgrade() {
                let _ = inputs.send(Input::PageCaptured { page, html: result.ok() });
            }
        });
        self.send(EngineCommand::ReadPage { reply });
        self.message("Saving the page…");
    }

    fn save_page(&self, page: CapturedPage, html: Option<String>) {
        let Some(html) = html else { return self.message("This page is too large to be saved.") };
        let (services, inputs) = (self.services.clone(), self.inputs.clone());
        self.network.spawn(async move {
            let CapturedPage { url, title } = page;
            let archive =
                browser_net::archive(&services.client, &services.policy, html, &url, false);
            let result = match archive.await {
                Ok(archive) => {
                    if archive.missing > 0 {
                        tracing::info!(
                            missing = archive.missing,
                            "saved a page without some parts"
                        );
                    }
                    let write = move || {
                        services.saved.add(url.as_str(), &title, &archive.html).map(|()| title)
                    };
                    match tokio::task::spawn_blocking(write).await {
                        Ok(result) => result.map_err(|error| error.to_string()),
                        Err(error) => Err(error.to_string()),
                    }
                }
                Err(error) => Err(error.to_string()),
            };
            if let Some(inputs) = inputs.upgrade() {
                let _ = inputs.send(Input::PageSaved(result));
            }
        });
    }

    /// Shows a saved page in the active tab if there is nothing in it, or else in a new one.
    fn show_saved(&mut self, url: Url, html: String) {
        let tab = match self.session.active().filter(|tab| tab.url().is_none() && !tab.is_private())
        {
            Some(tab) => tab.id(),
            None => {
                self.leave_active_tab();
                self.open_tab(false, true)
            }
        };
        let _ = self.session.set_home(tab, false);
        self.activate_in_engine();
        self.apply(tab, TabInput::Navigate(url.clone()));
        self.page(tab).show(url.as_str());
        self.follow_page(tab);
        let _ = self.session.set_offline(tab, true);
        let options = self.options(tab);
        self.send(EngineCommand::ShowSaved { tab, url, options, html });
    }

    /// Loads the active page again to apply something new to it.
    fn reload_if_shown(&mut self) {
        let shown = self
            .session
            .active()
            .is_some_and(|tab| tab.is_live() && !tab.shows_home() && !tab.details().offline);
        if shown {
            self.reload();
        }
    }

    fn render_article(&self, tab: TabId, url: Url, html: String) {
        use browser_core::Theme;
        let theme = match self.config.theme {
            Theme::System => ReaderTheme::System,
            Theme::Light => ReaderTheme::Light,
            Theme::Dark => ReaderTheme::Dark,
            Theme::Amoled => ReaderTheme::Amoled,
        };
        let inputs = self.inputs.clone();
        self.network.spawn_blocking(move || {
            let html = browser_reader::render(&html, &url, theme)
                .map(|page| page.html)
                .map_err(|error| error.to_string());
            if let Some(inputs) = inputs.upgrade() {
                let _ = inputs.send(Input::ReaderReady { tab, url, html });
            }
        });
    }

    fn show_article(&mut self, tab: TabId, url: &Url, html: Result<String, String>) {
        // The user may have moved on meanwhile.
        if self.tab(tab).and_then(Tab::url) != Some(url) {
            return;
        }
        match html {
            Ok(html) => {
                self.page(tab).show(url.as_str());
                self.follow_page(tab);
                let _ = self.session.set_reader_active(tab, true);
                self.send(EngineCommand::ShowReader { tab, html });
            }
            Err(reason) => self.message(reason),
        }
    }

    fn after_grouping(&mut self, result: Result<(), SessionError>) {
        match result {
            Ok(()) => self.save_soon(),
            // Normal when the tab was closed meanwhile.
            Err(error) => tracing::debug!(%error, "could not change a group"),
        }
    }

    fn archive_old_tabs(&mut self) {
        let days = u64::from(self.config.archive_days);
        if days == 0 {
            return;
        }
        let age = Duration::from_secs(days * 24 * 60 * 60);
        let limit = SystemTime::now().checked_sub(age).map(|time| time.duration_since(UNIX_EPOCH));
        let Some(Ok(limit)) = limit else { return };
        let limit = i64::try_from(limit.as_millis()).unwrap_or(i64::MAX);
        for tab in self.session.archive_before(limit) {
            self.drop_page(tab);
            self.save_soon();
        }
    }

    /// Shows the start page if the user was away for long.
    fn start_afresh(&mut self) {
        let away = self.hidden_since.take().and_then(|since| since.elapsed().ok());
        let limit = Duration::from_secs(u64::from(self.config.fresh_start_minutes) * 60);
        let is_page = self.session.active().is_some_and(|tab| !tab.shows_home());
        if limit.is_zero() || away.is_none_or(|away| away < limit) || !is_page {
            return;
        }
        let blank = |tab: &&Tab| tab.url().is_none() && !tab.is_live() && !tab.is_private();
        let blank = self.session.tabs().iter().find(blank).map(Tab::id);
        let tab = match blank {
            Some(tab) => tab,
            None => self.session.open(true),
        };
        let _ = self.session.activate(tab);
        self.fresh_tab = Some(tab);
        self.activate_in_engine();
    }

    /// Notes which sites are open, and forgets those that no longer are after a while, in
    /// which the user can go back.
    fn follow_sites(&mut self) {
        let open = self.open_sites();
        let closed: Vec<_> =
            self.visited_sites.keys().filter(|site| !open.contains_key(*site)).cloned().collect();
        for (site, hosts) in open {
            self.visited_sites.entry(site).or_default().extend(hosts);
        }
        for site in closed {
            let inputs = self.inputs.clone();
            self.network.spawn(async move {
                tokio::time::sleep(FORGET_DELAY).await;
                if let Some(inputs) = inputs.upgrade() {
                    let _ = inputs.send(Input::ForgetSite(site));
                }
            });
        }
    }

    /// The hosts that normal tabs show, by site.
    fn open_sites(&self) -> HashMap<String, HashSet<String>> {
        let mut open: HashMap<String, HashSet<String>> = HashMap::new();
        for tab in self.session.tabs().iter().filter(|tab| !tab.is_private()) {
            let url = tab.url().filter(|url| matches!(url.scheme(), "http" | "https"));
            if let Some(host) = url.and_then(Url::host_str) {
                let site = browser_net::registrable_domain(host).to_owned();
                open.entry(site).or_default().insert(host.to_owned());
            }
        }
        open
    }

    fn forget_site(&mut self, site: &str) {
        if !self.config.forget_sites || self.open_sites().contains_key(site) {
            return;
        }
        for host in self.visited_sites.remove(site).unwrap_or_default() {
            self.send(EngineCommand::ClearSite { host, reply: Box::new(|_| {}) });
        }
    }

    fn forget_closed_sites(&mut self) {
        for site in self.visited_sites.keys().cloned().collect::<Vec<_>>() {
            self.forget_site(&site);
        }
    }

    async fn exit(&mut self) {
        let closes_all = self.config.close_tabs_on_exit;
        let tabs = self.session.tabs().iter().filter(|tab| closes_all || tab.is_private());
        let tabs: Vec<_> = tabs.map(Tab::id).collect();
        self.session.close_all(&tabs);
        for tab in tabs {
            self.drop_page(tab);
        }
        if closes_all {
            self.session.forget_closed_tabs();
        }
        self.react().await;
        self.forget_closed_sites();
        self.send(EngineCommand::ActivateTab(None));
        self.launch.leave();
        self.save();
    }

    async fn download(&mut self, request: Request) {
        if self.config.ask_where_to_save {
            return self.ask_where_to_save(request).await;
        }
        self.start_download(request).await;
    }

    async fn ask_where_to_save(&mut self, request: Request) {
        if self.asked_downloads.len() >= MAX_ASKED_DOWNLOADS {
            self.downloads.refuse(request);
            return self.message("Too many downloads are waiting for an answer.");
        }
        let name = request.suggested_name();
        let total = request.body.as_ref().and_then(|body| body.total);
        let host = request.url.host_str().map(str::to_owned);
        let prompt = self.prompts.ask_where_to_save(host, request.private, name, total);
        self.asked_downloads.insert(prompt.id, request);
        self.notice(Notice::Prompt(prompt));
    }

    async fn answer_where_to_save(&mut self, id: u64, answer: PromptAnswer) {
        let Some(mut request) = self.asked_downloads.remove(&id) else { return };
        let PromptAnswer::Save { file_name, folder } = answer else {
            return self.downloads.refuse(request);
        };
        let name = browser_net::download::chosen_name(&file_name);
        request.file_name = name.or_else(|| Some(request.suggested_name()));
        request.named = true;
        request.folder = folder;
        self.start_download(request).await;
    }

    fn drop_questions_about_private_downloads(&mut self) {
        let private = self.asked_downloads.iter().filter(|(_, request)| request.private);
        for id in private.map(|(id, _)| *id).collect::<Vec<_>>() {
            if let Some(request) = self.asked_downloads.remove(&id) {
                self.downloads.refuse(request);
            }
            self.notice(Notice::PromptDismissed(id));
        }
    }

    async fn start_download(&mut self, request: Request) {
        match self.downloads.add(request).await {
            Ok(file_name) => self.message(format!("Downloading {file_name}")),
            Err(reason) => self.message(reason),
        }
    }

    fn remember_visit(&self, tab: TabId, url: &Url) {
        let Some(tab) = self.tab(tab).filter(|tab| self.is_remembered(tab)) else { return };
        if !matches!(url.scheme(), "http" | "https")
            || tab.details().reader_active
            || tab.details().offline
        {
            return;
        }
        let title = tab.title().filter(|_| tab.url() == Some(url));
        if let Err(error) = self.services.storage.record_visit(url.as_str(), title) {
            tracing::error!(%error, "could not record a visit");
        }
    }

    fn remember_title(&self, tab: TabId, title: &str) {
        let shown = self.pages.get(&tab).is_some_and(PageLoad::is_committed);
        if let Some(tab) = self.tab(tab).filter(|tab| shown && self.is_remembered(tab))
            && let Some(url) = tab.url()
            && let Err(error) = self.services.storage.update_title(url.as_str(), title)
        {
            tracing::error!(%error, "could not record a title");
        }
    }

    /// The title of the next page can arrive before the last one was left. The tab notices
    /// that and gives the last one its title back, which the history has to follow.
    fn correct_title(&self, tab: TabId, index: usize, before: &HistoryEntry) {
        let Some(tab) = self.tab(tab).filter(|tab| self.is_remembered(tab)) else { return };
        if let Some(entry) = tab.history().entries().get(index)
            && let Some(title) = &entry.title
            && entry.url == before.url
            && entry.title != before.title
            && let Err(error) = self.services.storage.update_title(entry.url.as_str(), title)
        {
            tracing::error!(%error, "could not correct a title");
        }
    }

    fn is_remembered(&self, tab: &Tab) -> bool {
        self.config.save_history && !tab.is_private()
    }

    /// Deletes what was asked for, and says so once the engine is done as well.
    async fn clear_data(&mut self, options: ClearOptions, done: &str) {
        let ClearOptions { history, site_data, cache, downloads, saved_pages } = options;
        let mut failed = Vec::new();
        if history {
            self.services.clear_logs();
            self.session.forget_closed_tabs();
            self.services.thumbnails.keep_only(self.session.tabs());
            if let Err(error) = self.services.storage.clear_browsing_data() {
                tracing::error!(%error, "could not clear the history");
                failed.push("history");
            }
        }
        if cache {
            self.services.resolver.clear_cache();
        }
        if downloads {
            for id in self.downloads.all().iter().map(|download| download.id).collect::<Vec<_>>() {
                self.downloads.remove(id).await;
            }
        }
        if saved_pages && let Err(error) = self.services.saved.clear() {
            tracing::error!(%error, "could not delete the saved pages");
            failed.push("saved pages");
        }
        let message = if failed.is_empty() {
            done.to_owned()
        } else {
            format!("Not everything could be deleted: {}.", failed.join(", "))
        };
        let inputs = self.inputs.clone();
        let reply = Box::new(move |_| {
            if let Some(inputs) = inputs.upgrade() {
                let _ = inputs.send(Input::Deleted(message));
            }
        });
        self.send(EngineCommand::ClearBrowsingData { sites: site_data, cache, reply });
    }

    async fn burn(&mut self) {
        // Without tabs first, so that no page can store anything new.
        for tab in self.session.tabs().iter().map(Tab::id).collect::<Vec<_>>() {
            let _ = self.session.close(tab);
            self.drop_page(tab);
        }
        self.session.open(true);
        self.activate_in_engine();
        let options =
            ClearOptions { history: true, site_data: true, cache: true, ..Default::default() };
        self.clear_data(options, "Burned: tabs, history, cookies, site data and cache are gone.")
            .await;
        self.save();
    }

    async fn config_changed(&mut self) {
        let before = std::mem::replace(&mut self.config, self.services.config());
        self.configure_engine();
        if before.force_dark != self.config.force_dark
            || before.block_scripts != self.config.block_scripts
            || before.block_cookies != self.config.block_cookies
        {
            self.reload_if_shown();
        }
        if before.default_zoom != self.config.default_zoom {
            let live = self.session.tabs().iter().filter(|tab| tab.is_live());
            for tab in live.map(Tab::id).collect::<Vec<_>>() {
                self.follow_site(tab);
            }
        }
        if self.config.forget_sites {
            self.follow_sites();
        } else {
            self.visited_sites.clear();
        }
        self.session.set_inherit_groups(self.config.links_stay_in_group);
        if before.archive_days != self.config.archive_days {
            self.archive_old_tabs();
        }
        self.downloads.set_parallel(self.config.parallel_downloads).await;
        match self.config.homepage_url() {
            Ok(homepage) => self.homepage = homepage,
            Err(error) => tracing::error!(%error, "keeping the old homepage"),
        }
        self.page.of = None;
        if !self.config.restore_session
            && let Err(error) = std::fs::remove_file(&self.session_path)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            tracing::error!(%error, "could not delete the saved session");
        }
        self.notice(Notice::Settings(Box::new((&self.config).into())));
    }

    fn apply(&mut self, tab: TabId, input: TabInput) {
        match self.session.apply(tab, input) {
            Ok(()) => {}
            // Normal: the engine had events in flight when the tab closed or crashed.
            Err(error @ (SessionError::UnknownTab(_) | SessionError::Transition(_))) => {
                tracing::debug!(%error, "ignored a late event");
            }
            Err(error) => tracing::error!(%error, "could not update a tab"),
        }
    }

    fn send(&self, command: EngineCommand) {
        if let Err(error) = self.engine.send(command) {
            tracing::warn!(%error, "engine command dropped");
        }
    }

    fn notice(&self, notice: Notice) {
        let _ = self.notices.send(notice);
    }

    fn message(&self, text: impl Into<String>) {
        self.notice(Notice::Message(text.into()));
    }

    fn publish_state(&mut self) {
        self.look_up_page();
        let live = self.session.tabs().iter().filter(|tab| tab.is_live()).count();
        let hibernated = self.session.tabs().iter().filter(|tab| tab.is_hibernated()).count();
        self.services.live_tabs.store(live, Ordering::Relaxed);
        self.services.hibernated_tabs.store(hibernated, Ordering::Relaxed);
        let (blocked_total, saved_bytes, saved_millis) = self.services.blocked_total();
        let state = BrowserState {
            active_tab: self.session.active().map(|tab| self.info(tab)),
            tabs: self.session.tabs().iter().map(TabSummary::from).collect(),
            groups: self.session.groups().map(TabGroup::from).collect(),
            can_undo_close: self.session.can_undo_close(),
            blocked_requests: self.services.policy.stats().blocked,
            blocked_total,
            saved_bytes,
            saved_millis,
            find: self.find,
        };
        self.state.send_if_modified(|current| {
            let changed = *current != state;
            *current = state;
            changed
        });
    }

    fn look_up_page(&mut self) {
        let tab = self.session.active();
        let of = tab.map_or((None, false), |tab| (tab.url().cloned(), tab.is_private()));
        if self.page.of.as_ref() == Some(&of) {
            return;
        }
        let services = &self.services;
        self.page.shield_enabled = of.0.as_ref().is_some_and(|url| services.blocker.protects(url));
        self.page.shields = of.0.as_ref().map(|url| services.shield_choices(url, of.1));
        self.page.bookmarked = of.0.as_ref().is_some_and(|url| {
            services.storage.is_bookmarked(url.as_str()).unwrap_or_else(|error| {
                tracing::error!(%error, "could not look for a bookmark");
                false
            })
        });
        self.page.of = Some(of);
    }

    fn info(&self, tab: &Tab) -> TabInfo {
        let details = tab.details();
        let home = tab.shows_home();
        let view = self.view(tab.id()).filter(|_| !home);
        let way_back = self.way_back(tab);
        let error = view.as_ref().and_then(|view| view.error);
        let encrypted = tab.url().is_some_and(|url| url.scheme() == "https");
        TabInfo {
            id: tab.id().0,
            url: tab.url().map(ToString::to_string),
            title: tab.title().map(str::to_owned),
            host: view.as_ref().map(|view| view.host.clone()).unwrap_or_default(),
            domain: tab
                .url()
                .and_then(Url::host_str)
                .map(browser_net::registrable_domain)
                .unwrap_or_default()
                .to_owned(),
            state: tab.state().into(),
            loading: view.as_ref().is_some_and(|view| view.loading),
            slow: view.as_ref().is_some_and(|view| view.slow),
            error,
            http_error: view.as_ref().and_then(|view| view.http_error),
            can_go_insecure: encrypted && error.is_some_and(LoadError::may_be_encryption),
            progress: view.as_ref().map_or(0, |view| view.progress.max(tab.progress())),
            can_go_back: way_back.is_some_and(|way| way != WayBack::Close),
            can_go_forward: details.home_first || (!home && tab.history().can_go_forward()),
            private: tab.is_private(),
            desktop_mode: details.desktop_mode,
            zoom_percent: details.zoom_percent,
            shield_enabled: self.page.shield_enabled,
            shields: self.page.shields.unwrap_or_else(|| {
                ShieldChoices::new(browser_storage::SiteSettings::default(), &self.config)
            }),
            blocked_on_page: details.blocked_requests,
            security: details.security.into(),
            reader_active: details.reader_active,
            bookmarked: self.page.bookmarked,
            home,
            offline: details.offline,
            closes_on_back: way_back == Some(WayBack::Close),
        }
    }

    /// Schedules a save without postponing one that is already due.
    fn save_soon(&mut self) {
        self.save_at.get_or_insert_with(|| Instant::now() + SAVE_DELAY);
    }

    fn save(&mut self) {
        self.save_at = None;
        self.services.save_counters();
        self.services.thumbnails.keep_only(self.session.tabs());
        if !self.config.restore_session {
            return;
        }
        if let Err(error) = self.session.snapshot().save(&self.session_path) {
            tracing::error!(%error, "could not save the session");
        }
    }
}

/// Whether an address belongs to an app that pays, as those for UPI in India.
fn is_payment(url: &Url) -> bool {
    const SCHEMES: [&str; 9] =
        ["upi", "tez", "gpay", "phonepe", "paytmmp", "paytm", "credpay", "bhim", "mobikwik"];
    let is_payment = |scheme: &str| SCHEMES.contains(&scheme);
    is_payment(url.scheme())
        || (url.scheme() == "intent"
            && url.as_str().split(';').filter_map(|it| it.strip_prefix("scheme=")).any(is_payment))
}

fn find_tab(session: &SessionManager, id: TabId) -> Option<&Tab> {
    session.tabs().iter().find(|tab| tab.id() == id)
}

#[cfg(test)]
#[path = "controller_tests.rs"]
#[expect(clippy::indexing_slicing, clippy::unwrap_used)]
mod tests;
