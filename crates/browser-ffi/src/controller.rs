//! Connects the browser model, the engine and the user interface.
//!
//! One task owns the session. User actions, engine events and news about downloads
//! arrive through the same queue, so they are handled strictly in order and nothing
//! needs a lock.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use browser_core::{
    BrowserConfig, BrowserEvent, ConfigError, DownloadId, EventBus, MemoryPressure, Navigation,
    Security, SessionError, SessionManager, SessionSnapshot, Tab, TabId, TabIdAllocator, TabInput,
    TabState, Url, classify, resolve_input, site_of,
};
use browser_engine::{EngineCommand, EngineEvent, EngineHandle, LoadPhase, PageOptions};
use browser_reader::ReaderTheme;
use tokio::runtime::Handle;
use tokio::sync::broadcast;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, WeakUnboundedSender};
use tokio::sync::watch;
use tokio::time::{Instant, sleep_until};

use crate::downloads::{Downloads, Report, Request};
use crate::notify::{Notice, notify};
use crate::prompts::{Prompts, Resolution};
use crate::services::Services;
use crate::types::{
    BrowserListener, BrowserState, DownloadInfo, FindState, PromptAnswer, TabInfo, TabSummary,
};

/// How long to collect changes before writing the session to disk.
const SAVE_DELAY: Duration = Duration::from_secs(2);
const THUMBNAIL_WIDTH: u32 = 360;

#[derive(Debug)]
pub(crate) enum Input {
    Open(String),
    OpenInTab {
        text: String,
        private: bool,
        background: bool,
    },
    NewTab {
        private: bool,
    },
    Reload,
    Stop,
    Back,
    Forward,
    Home,
    Activate(TabId),
    Switch {
        forward: bool,
    },
    Close(TabId),
    CloseActiveTab,
    ClosePrivateTabs,
    UndoClose,
    UpdateThumbnail,
    ThumbnailReady(TabId, Vec<u8>),
    SetVisible(bool),
    ClearBrowsingData,
    ConfigChanged,
    /// Bookmarks changed.
    LibraryChanged,
    SetZoom(u32),
    SetDesktopMode(bool),
    SetShield(bool),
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
    Find(String),
    FindNext {
        forward: bool,
    },
    AnswerPrompt(u64, PromptAnswer),
    StartDownload(String),
    PauseDownload(DownloadId),
    ResumeDownload(DownloadId),
    RemoveDownload(DownloadId),
    DownloadSaved(DownloadId, String),
    Download(DownloadId, Report),
    TrimMemory(MemoryPressure),
    Engine(EngineEvent),
}

pub(crate) struct Controller {
    services: Arc<Services>,
    data_dir: PathBuf,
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
    pub fn new(services: Arc<Services>, data_dir: PathBuf) -> Self {
        let bus = EventBus::default();
        let session = SessionManager::new(bus.clone());
        Self { services, data_dir, session, bus }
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
        let Self { services, data_dir, bus, session } = self;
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
        let infos = downloads.all().iter().map(DownloadInfo::from).collect();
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
            state,
            download_list,
            notices,
            save_at: None,
            finding: false,
            find: None,
            page: PageFacts::default(),
        };
        runtime.spawn(running.run(inputs));
        Ok(())
    }
}

/// What storage says about the address in the active tab.
#[derive(Default)]
struct PageFacts {
    /// The address and whether the tab is private. `None` to look again.
    of: Option<(Option<Url>, bool)>,
    shield_enabled: bool,
    bookmarked: bool,
}

struct Running {
    services: Arc<Services>,
    session: SessionManager,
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
    state: watch::Sender<BrowserState>,
    download_list: watch::Sender<Vec<DownloadInfo>>,
    notices: UnboundedSender<Notice>,
    save_at: Option<Instant>,
    /// Whether the user is searching the page. Results may still arrive after that.
    finding: bool,
    find: Option<FindState>,
    page: PageFacts,
}

impl Running {
    async fn run(mut self, mut inputs: UnboundedReceiver<Input>) {
        self.restore();
        self.show_active_tab();
        self.react().await;
        self.publish_state();

        loop {
            let save_at = self.save_at;
            tokio::select! {
                input = inputs.recv() => match input {
                    Some(input) => {
                        self.handle(input).await;
                        self.react().await;
                        self.publish_state();
                    },
                    None => return self.save(),
                },
                () = sleep_until(save_at.unwrap_or_else(Instant::now)), if save_at.is_some() => {
                    self.save();
                },
            }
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
                if let Some(url) = self.resolve(&text) {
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
            Input::Home => {
                let homepage = self.homepage.clone();
                self.navigate(homepage);
            }
            Input::Reload => self.reload(),
            Input::Stop => self.with_active(EngineCommand::Stop),
            Input::Back => self.with_active(EngineCommand::GoBack),
            Input::Forward => self.with_active(EngineCommand::GoForward),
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
            Input::ClosePrivateTabs => {
                let private = self.session.tabs().iter().filter(|tab| tab.is_private());
                for tab in private.map(Tab::id).collect::<Vec<_>>() {
                    let _ = self.session.close(tab);
                    self.send(EngineCommand::CloseTab(tab));
                }
                self.show_active_tab();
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
                if !visible {
                    // Android may kill a background app without further notice.
                    self.save();
                }
            }
            Input::ClearBrowsingData => self.clear_browsing_data(),
            Input::ConfigChanged => self.config_changed(),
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
                if self.change_site(|site| site.shield_exempt = !enabled).is_some() {
                    self.page.of = None;
                    self.reload();
                }
            }
            Input::ToggleReader => self.toggle_reader(),
            Input::PageRead { tab, url, html } => self.render_article(tab, url, html),
            Input::ReaderReady { tab, url, html } => self.show_article(tab, &url, html),
            Input::Find(text) => {
                self.find = None;
                self.finding = !text.is_empty();
                self.send(EngineCommand::Find(text));
            }
            Input::FindNext { forward } => self.send(EngineCommand::FindNext { forward }),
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
                    let request = Request { url, file_name: None, mime: None, page, private };
                    self.download(request).await;
                }
                Err(_) => self.message("This link has no valid address."),
            },
            Input::PauseDownload(id) => self.downloads.pause(id).await,
            Input::ResumeDownload(id) => self.downloads.resume(id).await,
            Input::RemoveDownload(id) => self.downloads.remove(id).await,
            Input::DownloadSaved(id, uri) => {
                self.downloads.saved(id, uri).await;
                if !self.session.tabs().iter().any(Tab::is_private) {
                    self.downloads.end_private_session().await;
                }
            }
            Input::Download(id, report) => self.downloads.report(id, report).await,
            Input::TrimMemory(pressure) => {
                let tabs = self.session.for_pressure(pressure);
                self.hibernate(tabs);
            }
            Input::Engine(event) => self.handle_engine(event).await,
        }
    }

    async fn handle_engine(&mut self, event: EngineEvent) {
        match event {
            EngineEvent::Load { tab, phase } => {
                let input = match phase {
                    LoadPhase::Started => TabInput::LoadStarted,
                    LoadPhase::HeadParsed => TabInput::HeadParsed,
                    LoadPhase::Finished => TabInput::LoadFinished,
                    LoadPhase::Stopped => TabInput::LoadStopped,
                };
                self.apply(tab, input);
                if phase == LoadPhase::Finished {
                    self.remember_visit(tab);
                }
            }
            EngineEvent::UrlChanged { tab, url } => {
                self.apply(tab, TabInput::UrlChanged(url));
                self.follow_site(tab);
            }
            EngineEvent::TitleChanged { tab, title } => {
                if let Some(title) = &title {
                    self.remember_title(tab, title);
                }
                self.apply(tab, TabInput::TitleChanged(title));
                self.save_soon();
            }
            EngineEvent::HistoryChanged { tab, urls, current } => {
                self.apply(tab, TabInput::HistoryChanged { urls, current });
                self.save_soon();
            }
            EngineEvent::ResourceRequested { tab } => self.apply(tab, TabInput::ResourceRequested),
            EngineEvent::RequestBlocked { tab, url, reason } => {
                if let Some(tab) = tab {
                    let _ = self.session.count_blocked_request(tab);
                }
                self.bus.publish(BrowserEvent::RequestBlocked { tab, url, reason });
            }
            EngineEvent::PopupOpened { tab, opener } => {
                self.leave_active_tab();
                self.session.adopt_popup(tab, opener);
                self.activate_in_engine();
            }
            EngineEvent::CloseRequested { tab } => self.close(tab),
            EngineEvent::PageCrashed { tab, reason } => self.apply(tab, TabInput::Crashed(reason)),
            EngineEvent::SecurityChanged { tab, security } => {
                let _ = self.session.set_security(tab, security);
            }
            EngineEvent::Prompt { tab, id, prompt } => {
                let Some(tab) = find_tab(&self.session, tab) else { return };
                match self.prompts.ask(tab, id, prompt, &self.services) {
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
            EngineEvent::ExternalLink { tab, link } => {
                let Some(tab) = find_tab(&self.session, tab) else { return };
                if let Some(prompt) = self.prompts.offer(tab, &link) {
                    self.notice(Notice::Prompt(prompt));
                }
            }
            EngineEvent::DownloadRequested { tab, url, file_name, mime } => {
                let Some(tab) = self.tab(tab) else { return };
                let (page, private) = (tab.url().cloned(), tab.is_private());
                let file_name = Some(file_name);
                self.download(Request { url, file_name, mime, page, private }).await;
            }
            EngineEvent::FindResult { tab, current, total } => {
                if self.finding && self.session.active_id() == Some(tab) {
                    self.find = Some(FindState { current, total });
                }
            }
            EngineEvent::PageAtTop(at_top) => self.notice(Notice::PageAtTop(at_top)),
            EngineEvent::ClipboardWrite(text) => self.notice(Notice::ClipboardWrite(text)),
            EngineEvent::ClipboardWanted { id } => self.notice(Notice::ClipboardRead(id)),
            EngineEvent::PositionWanted { high_accuracy } => {
                self.notice(Notice::LocationWanted { high_accuracy });
            }
            EngineEvent::PositionNotWanted => self.notice(Notice::LocationNotWanted),
            EngineEvent::AccessibilityTree(nodes) => {
                let nodes = nodes.into_iter().map(Into::into).collect();
                self.notice(Notice::AccessibilityTree(nodes));
            }
            EngineEvent::KeyboardRequested { tab, multiline } => {
                self.bus.publish(BrowserEvent::KeyboardRequested { tab, multiline });
            }
            EngineEvent::KeyboardDismissed { tab } => {
                self.bus.publish(BrowserEvent::KeyboardDismissed { tab });
            }
            EngineEvent::Failed { reason } => {
                self.bus.publish(BrowserEvent::EngineFailed { reason });
            }
        }
    }

    /// Does what follows from the changes that an input made.
    async fn react(&mut self) {
        let (mut downloads_changed, mut private_ended) = (false, false);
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
            self.services.thumbnails.keep_only(self.session.tabs());
            self.downloads.end_private_session().await;
            downloads_changed = true;
        }
        if downloads_changed {
            let infos = self.downloads.all().iter().map(DownloadInfo::from).collect();
            self.download_list.send_replace(infos);
        }
        let max_live = usize::try_from(self.config.max_live_tabs).unwrap_or(usize::MAX);
        let tabs = self.session.to_hibernate(max_live);
        self.hibernate(tabs);
    }

    fn tab(&self, id: TabId) -> Option<&Tab> {
        find_tab(&self.session, id)
    }

    /// The address for what the user typed, unless something else happens with it.
    fn resolve(&mut self, text: &str) -> Option<Url> {
        let url = match resolve_input(text, &self.config.search_engine) {
            Ok(url) => url,
            Err(error) => {
                self.message(error.to_string());
                return None;
            }
        };
        match classify(&url) {
            Navigation::Web => Some(url),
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
        let Some(url) = self.resolve(text) else { return };
        if background {
            let tab = self.open_tab(private, false);
            self.load(tab, url);
        } else {
            self.leave_active_tab();
            self.open_tab(private, true);
            self.navigate(url);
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
        self.activate_in_engine();
        self.load(tab, url);
    }

    /// Loads an address, or loads it again if the tab lost its page.
    fn load(&mut self, tab: TabId, url: Url) {
        let same = self.tab(tab).and_then(Tab::url) == Some(&url);
        self.apply(tab, if same { TabInput::Reload } else { TabInput::Navigate(url.clone()) });
        let (zoom, desktop) = self.site_choices(tab);
        let _ = self.session.set_zoom_percent(tab, zoom);
        let _ = self.session.set_desktop_mode(tab, desktop);
        let _ = self.session.set_reader_active(tab, false);
        let options = self.options(tab);
        self.send(EngineCommand::Load { tab, url, options });
    }

    fn options(&self, tab: TabId) -> PageOptions {
        self.tab(tab).map_or_else(PageOptions::default, |tab| PageOptions {
            private: tab.is_private(),
            zoom: tab.details().zoom_percent as f32 / 100.0,
            desktop: tab.details().desktop_mode,
        })
    }

    /// The zoom level and desktop mode for the site in a tab.
    fn site_choices(&self, tab: TabId) -> (u32, bool) {
        let settings = self
            .tab(tab)
            .and_then(|tab| Some((site_of(tab.url()?)?, tab.is_private())))
            .map(|(site, private)| self.services.site_settings(&site, private))
            .unwrap_or_default();
        (settings.zoom_percent.unwrap_or(100), settings.desktop_mode)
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
        self.apply(tab, TabInput::Reload);
        self.send(EngineCommand::Reload(tab));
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

    fn reload(&mut self) {
        let Some(tab) = self.session.active() else { return };
        let (id, crashed, url) = (tab.id(), tab.state() == TabState::Crashed, tab.url().cloned());
        match url {
            // The crashed document cannot reload itself.
            Some(url) if crashed => self.load(id, url),
            Some(_) => {
                self.apply(id, TabInput::Reload);
                // Reloading leads back to the page as it is.
                let _ = self.session.set_reader_active(id, false);
                self.send(EngineCommand::Reload(id));
            }
            None => {}
        }
    }

    fn close(&mut self, tab: TabId) {
        if let Err(error) = self.session.close(tab) {
            tracing::debug!(%error, "nothing to close");
            return;
        }
        self.send(EngineCommand::CloseTab(tab));
        self.show_active_tab();
        self.save_soon();
    }

    /// Makes the engine show the active tab, loading it if it has no page. There is
    /// always a tab: without one, the homepage opens.
    fn show_active_tab(&mut self) {
        let Some(tab) = self.session.active() else {
            let homepage = self.homepage.clone();
            return self.navigate(homepage);
        };
        let (id, state, url) = (tab.id(), tab.state(), tab.url().cloned());
        self.activate_in_engine();
        if let (TabState::Blank, Some(url)) = (state, url) {
            self.load(id, url);
        }
    }

    /// Takes a picture of the active tab for the tab switcher.
    fn leave_active_tab(&self) {
        let Some(tab) = self.session.active() else { return };
        if !tab.is_live() || !matches!(tab.state(), TabState::Interactive | TabState::Complete) {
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
                self.send(EngineCommand::CloseTab(tab));
                self.save_soon();
            }
        }
    }

    fn activate_in_engine(&self) {
        self.send(EngineCommand::ActivateTab(self.session.active_id()));
    }

    fn with_active(&self, command: impl FnOnce(TabId) -> EngineCommand) {
        if let Some(tab) = self.session.active_id() {
            self.send(command(tab));
        }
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
                self.apply(tab, TabInput::Reload);
                let _ = self.session.set_reader_active(tab, true);
                self.send(EngineCommand::ShowReader { tab, html });
            }
            Err(reason) => self.message(reason),
        }
    }

    async fn download(&mut self, request: Request) {
        match self.downloads.add(request).await {
            Ok(file_name) => self.message(format!("Downloading {file_name}")),
            Err(reason) => self.message(reason),
        }
    }

    /// Adds the page to the history, if it is one and not an error message.
    fn remember_visit(&self, tab: TabId) {
        let Some(tab) = self.tab(tab).filter(|tab| self.is_remembered(tab)) else { return };
        let is_page = matches!(
            tab.details().security,
            Security::Secure | Security::Insecure | Security::CertificateBypassed
        );
        if let (Some(url), true, false) = (tab.url(), is_page, tab.details().reader_active)
            && let Err(error) = self.services.storage.record_visit(url.as_str(), tab.title())
        {
            tracing::error!(%error, "could not record a visit");
        }
    }

    /// Pages can change their title long after they were loaded.
    fn remember_title(&self, tab: TabId, title: &str) {
        if let Some(tab) = self.tab(tab).filter(|tab| self.is_remembered(tab))
            && let (Some(url), TabState::Complete) = (tab.url(), tab.state())
            && let Err(error) = self.services.storage.update_title(url.as_str(), title)
        {
            tracing::error!(%error, "could not record a title");
        }
    }

    fn is_remembered(&self, tab: &Tab) -> bool {
        self.config.save_history && !tab.is_private()
    }

    fn clear_browsing_data(&mut self) {
        self.send(EngineCommand::ClearBrowsingData);
        self.services.resolver.clear_cache();
        self.session.forget_closed_tabs();
        if let Err(error) = self.services.storage.clear_browsing_data() {
            tracing::error!(%error, "could not clear the history");
            self.message("The history could not be deleted.");
        }
        self.services.thumbnails.keep_only(self.session.tabs());
    }

    fn config_changed(&mut self) {
        self.config = self.services.config();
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
        self.notice(Notice::Settings((&self.config).into()));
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
        let state = BrowserState {
            active_tab: self.session.active().map(|tab| self.info(tab)),
            tabs: self.session.tabs().iter().map(TabSummary::from).collect(),
            can_undo_close: self.session.can_undo_close(),
            blocked_requests: self.services.policy.stats().blocked,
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
        TabInfo {
            id: tab.id().0,
            url: tab.url().map(ToString::to_string),
            title: tab.title().map(str::to_owned),
            state: tab.state().into(),
            progress: tab.progress(),
            can_go_back: tab.history().can_go_back(),
            can_go_forward: tab.history().can_go_forward(),
            private: tab.is_private(),
            desktop_mode: details.desktop_mode,
            zoom_percent: details.zoom_percent,
            shield_enabled: self.page.shield_enabled,
            blocked_on_page: details.blocked_requests,
            security: details.security.into(),
            reader_active: details.reader_active,
            bookmarked: self.page.bookmarked,
        }
    }

    /// Schedules a save without postponing one that is already due.
    fn save_soon(&mut self) {
        self.save_at.get_or_insert_with(|| Instant::now() + SAVE_DELAY);
    }

    fn save(&mut self) {
        self.save_at = None;
        self.services.thumbnails.keep_only(self.session.tabs());
        if !self.config.restore_session {
            return;
        }
        if let Err(error) = self.session.snapshot().save(&self.session_path) {
            tracing::error!(%error, "could not save the session");
        }
    }
}

fn find_tab(session: &SessionManager, id: TabId) -> Option<&Tab> {
    session.tabs().iter().find(|tab| tab.id() == id)
}

#[cfg(test)]
#[path = "controller_tests.rs"]
#[expect(clippy::indexing_slicing, clippy::unwrap_used)]
mod tests;
