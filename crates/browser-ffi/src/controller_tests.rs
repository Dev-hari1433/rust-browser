use std::sync::Mutex;
use std::sync::mpsc::{self, Receiver, Sender};

use browser_core::Url;
use browser_engine::EngineError;

use super::*;
use crate::types::{
    Blocking, DownloadState, LoadState, Permission, Prompt, PromptKind, Settings, Theme,
};

const TIMEOUT: Duration = Duration::from_secs(10);

/// Reports what the controller asks of the engine.
struct Recorder(Mutex<Sender<String>>);

impl Recorder {
    fn execute(&self, command: EngineCommand) -> Result<(), EngineError> {
        let line = match command {
            EngineCommand::Load { tab, url, options, state } => {
                let mut line = format!("load {tab} {url}");
                if options.private {
                    line += " private";
                }
                if options.desktop {
                    line += " desktop";
                }
                if options.replace {
                    line += " replace";
                }
                if options.zoom != 1.0 {
                    line += &format!(" zoom {}", options.zoom);
                }
                if let Some(state) = state {
                    line += &format!(" from {state}");
                }
                line
            }
            EngineCommand::ActivateTab(Some(tab)) => format!("activate {tab}"),
            EngineCommand::CloseTab(tab) => format!("close {tab}"),
            EngineCommand::AnswerPrompt { id, answer } => format!("answer {id} {answer:?}"),
            EngineCommand::Thumbnail { reply, .. } => {
                reply(Ok(vec![1, 2, 3]));
                return Ok(());
            }
            EngineCommand::Cookies { reply, .. } => {
                reply(Ok(None));
                return Ok(());
            }
            EngineCommand::ActivateTab(None) => "activate nothing".to_owned(),
            EngineCommand::GoTo { tab, index } => format!("go {tab} {index}"),
            EngineCommand::ShowSaved { tab, url, html, .. } => format!("saved {tab} {url} {html}"),
            EngineCommand::Configure(settings) => {
                format!("configure {:?} {:?} {}", settings.doh, settings.dark, settings.console)
            }
            EngineCommand::SaveBody { body, path, reply } => {
                std::fs::write(&path, "from the engine").unwrap();
                reply(Ok(15));
                format!("save {body}")
            }
            EngineCommand::ClearSite { host, reply } => {
                reply(Ok(()));
                format!("clear site {host}")
            }
            EngineCommand::ClearBrowsingData { sites, cache, reply } => {
                reply(Ok(()));
                format!("clear {sites} {cache}")
            }
            EngineCommand::ReadPage { reply } => {
                reply(Ok(ARTICLE.to_owned() + &"<p>Many words, in one article.".repeat(100)));
                return Ok(());
            }
            other => format!("{other:?}"),
        };
        let _ = self.0.lock().unwrap().send(line);
        Ok(())
    }
}

const ARTICLE: &str = "<title>News</title><article><h1>News</h1>";

struct Listener {
    notes: Mutex<Sender<String>>,
    states: Mutex<Sender<BrowserState>>,
    prompts: Mutex<Sender<Prompt>>,
    downloads: Mutex<Sender<Vec<DownloadInfo>>>,
}

impl Listener {
    fn note(&self, text: impl Into<String>) {
        let _ = self.notes.lock().unwrap().send(text.into());
    }
}

impl BrowserListener for Listener {
    fn on_state_changed(&self, state: BrowserState) {
        let _ = self.states.lock().unwrap().send(state);
    }
    fn on_downloads_changed(&self, downloads: Vec<DownloadInfo>) {
        let _ = self.downloads.lock().unwrap().send(downloads);
    }
    fn on_settings_changed(&self, settings: Settings) {
        self.note(format!("settings {:?}", settings.theme));
    }
    fn on_message(&self, message: String) {
        self.note(message);
    }
    #[expect(clippy::panic)]
    fn on_engine_failed(&self, reason: String) {
        self.note(reason);
        panic!("like an exception thrown by Kotlin");
    }
    fn on_prompt(&self, prompt: Prompt) {
        let _ = self.prompts.lock().unwrap().send(prompt);
    }
    fn on_prompt_dismissed(&self, id: u64) {
        self.note(format!("dismissed {id}"));
    }
    fn on_internal_page(&self, page: InternalPage) {
        self.note(format!("page {page:?}"));
    }
}

struct Fixture {
    inputs: UnboundedSender<Input>,
    services: Arc<Services>,
    commands: Receiver<String>,
    notes: Receiver<String>,
    states: Receiver<BrowserState>,
    prompts: Receiver<Prompt>,
    downloads: Receiver<Vec<DownloadInfo>>,
    tab_ids: TabIdAllocator,
    directory: tempfile::TempDir,
    _runtime: tokio::runtime::Runtime,
}

impl Fixture {
    fn start() -> Self {
        Self::start_in(tempfile::tempdir().unwrap(), |_| {})
    }

    fn start_in(directory: tempfile::TempDir, change: impl FnOnce(&mut BrowserConfig)) -> Self {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap();
        let mut config =
            BrowserConfig { homepage: "https://home.test/".into(), ..Default::default() };
        change(&mut config);
        config.save(&directory.path().join("config.json")).unwrap();
        let services = Arc::new(Services::open(directory.path(), "test".into()).unwrap());

        let (commands_sender, commands) = mpsc::channel();
        let (notes_sender, notes) = mpsc::channel();
        let (states_sender, states) = mpsc::channel();
        let (prompts_sender, prompts) = mpsc::channel();
        let (downloads_sender, downloads) = mpsc::channel();
        let (inputs, receiver) = tokio::sync::mpsc::unbounded_channel();
        let controller = Controller::new(
            services.clone(),
            directory.path().to_owned(),
            LaunchGuard::begin(directory.path().join("launch")),
        );
        let tab_ids = controller.tab_ids();
        let recorder = Recorder(Mutex::new(commands_sender));
        let engine = EngineHandle::new(move |command| recorder.execute(command));
        let listener = Listener {
            notes: Mutex::new(notes_sender),
            states: Mutex::new(states_sender),
            prompts: Mutex::new(prompts_sender),
            downloads: Mutex::new(downloads_sender),
        };
        let environment = Environment {
            engine,
            network: runtime.handle().clone(),
            inputs: inputs.clone(),
            listener: Arc::new(listener),
        };
        controller.spawn(runtime.handle(), environment, receiver).unwrap();
        assert!(commands.recv_timeout(TIMEOUT).unwrap().starts_with("configure Off Some("));
        Self {
            inputs,
            services,
            commands,
            notes,
            states,
            prompts,
            downloads,
            tab_ids,
            directory,
            _runtime: runtime,
        }
    }

    /// With the homepage in the first tab.
    fn started() -> Self {
        let fixture = Self::start();
        fixture.expect_commands(&["activate tab-1", "load tab-1 https://home.test/"]);
        fixture
    }

    /// With the browser's own start page in the first tab, instead of a homepage.
    fn at_home() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let fixture = Self::start_in(directory, |config| config.homepage = HOME.into());
        fixture.expect_commands(&["activate tab-1"]);
        fixture
    }

    fn open(&self, tab: u64, address: &str) {
        self.send(Input::Open(address.into()));
        let load = format!("load tab-{tab} {address}");
        self.expect_commands(&[&format!("activate tab-{tab}"), &load]);
        self.arrive(tab, address);
        self.wait_for_tab(|tab| tab.state == LoadState::Complete);
    }

    fn open_privately(&self, tab: u64, address: &str) {
        self.send(Input::Open(address.into()));
        let load = format!("load tab-{tab} {address} private");
        self.expect_commands(&[&format!("activate tab-{tab}"), &load]);
    }

    fn send(&self, input: Input) {
        self.inputs.send(input).unwrap();
    }

    fn engine(&self, event: EngineEvent) {
        self.send(Input::Engine(event));
    }

    fn page(&self, tab: u64, event: PageEvent) {
        self.engine(EngineEvent::Page { tab: TabId(tab), event });
    }

    fn history(&self, tab: u64, addresses: &[&str], current: usize) {
        let urls = addresses.iter().map(|address| url(address)).collect();
        self.engine(EngineEvent::HistoryChanged {
            tab: TabId(tab),
            urls,
            current,
            title: None,
            state: None,
        });
    }

    /// What the engine reports when a page arrives.
    fn arrive(&self, tab: u64, address: &str) {
        self.arrive_titled(tab, &[address], 0, "Title");
    }

    fn arrive_titled(&self, tab: u64, history: &[&str], current: usize, title: &str) {
        let address = history[current];
        self.page(tab, PageEvent::Started { url: address.into() });
        self.page(tab, PageEvent::Location { url: address.into() });
        self.engine(EngineEvent::Visited { tab: TabId(tab), url: url(address) });
        self.history(tab, history, current);
        self.page(tab, PageEvent::Title(Some(title.into())));
        self.page(tab, PageEvent::Painted);
        self.page(tab, PageEvent::Security { secure: address.starts_with("https") });
        self.page(tab, PageEvent::Ended { success: true });
    }

    fn fail(&self, tab: u64, address: &str, error: LoadError) {
        let url = Some(address.to_owned());
        self.page(tab, PageEvent::Started { url: address.into() });
        self.page(tab, PageEvent::Failed { url, error, code: "CODE".into() });
        self.page(tab, PageEvent::Ended { success: false });
    }

    fn expect_commands(&self, expected: &[&str]) {
        for expected in expected {
            assert_eq!(self.commands.recv_timeout(TIMEOUT).unwrap(), *expected);
        }
    }

    fn note(&self) -> String {
        self.notes.recv_timeout(TIMEOUT).unwrap()
    }

    fn wait_for_state(&self, matches: impl Fn(&BrowserState) -> bool) -> BrowserState {
        loop {
            let state = self.states.recv_timeout(TIMEOUT).unwrap();
            if matches(&state) {
                return state;
            }
        }
    }

    fn wait_for_tab(&self, matches: impl Fn(&TabInfo) -> bool) -> TabInfo {
        self.wait_for_state(|state| state.active_tab.as_ref().is_some_and(&matches))
            .active_tab
            .unwrap()
    }
}

fn url(text: &str) -> Url {
    Url::parse(text).unwrap()
}

#[test]
fn starts_at_the_homepage_and_follows_the_engine() {
    let fixture = Fixture::started();
    fixture.send(Input::Open("example.com".into()));
    fixture.expect_commands(&["activate tab-1", "load tab-1 https://example.com/"]);

    fixture.arrive_titled(1, &["https://home.test/", "https://example.com/"], 1, "Example");
    let info = fixture.wait_for_tab(|tab| tab.state == LoadState::Complete);
    assert_eq!(info.url.as_deref(), Some("https://example.com/"));
    assert!(info.can_go_back && !info.can_go_forward && info.progress == 100);
    fixture.send(Input::Back);
    fixture.expect_commands(&["GoBack"]);
}

#[test]
fn crashed_pages_get_one_more_chance() {
    let fixture = Fixture::started();
    fixture.page(1, PageEvent::Crashed);
    fixture.expect_commands(&["load tab-1 https://home.test/"]);
    fixture.page(1, PageEvent::Crashed);
    fixture.wait_for_tab(|tab| tab.error == Some(LoadError::PageCrashed));
    assert_eq!(fixture.services.crashes.list().len(), 2);
    // Whoever asks for the page gets it.
    fixture.send(Input::Reload);
    fixture.expect_commands(&["load tab-1 https://home.test/"]);
    fixture.arrive(1, "https://home.test/");
    fixture.wait_for_tab(|tab| tab.error.is_none() && tab.state == LoadState::Complete);
}

#[test]
fn pages_that_android_ended_come_back_when_they_are_seen() {
    let fixture = Fixture::started();
    fixture.send(Input::SetVisible(false));
    fixture.page(1, PageEvent::Killed);
    fixture.expect_commands(&["SetVisible", "close tab-1"]);
    fixture.send(Input::SetVisible(true));
    fixture.expect_commands(&["SetVisible", "activate tab-1", "load tab-1 https://home.test/"]);
    // While it is seen, something is wrong with the page if that happens twice.
    fixture.page(1, PageEvent::Killed);
    fixture.expect_commands(&["load tab-1 https://home.test/"]);
    fixture.page(1, PageEvent::Killed);
    fixture.wait_for_tab(|tab| tab.error == Some(LoadError::PageKilled));
}

#[test]
fn failed_pages_say_why_and_lead_back() {
    let fixture = Fixture::at_home();
    fixture.open(1, "https://a.test/");
    fixture.send(Input::Open("https://b.test/".into()));
    fixture.expect_commands(&["activate tab-1", "load tab-1 https://b.test/"]);
    fixture.fail(1, "https://b.test/", LoadError::ConnectionRefused);
    let tab = fixture.wait_for_tab(|tab| tab.error.is_some());
    assert_eq!((tab.error, tab.host.as_str()), (Some(LoadError::ConnectionRefused), "b.test"));
    assert!(tab.can_go_back && tab.can_go_insecure && !tab.loading);
    let (reply, answer) = mpsc::channel();
    fixture.send(Input::ErrorReport(AppFacts::default(), reply));
    let report = answer.recv_timeout(TIMEOUT).unwrap();
    assert!(report.contains("Host: b.test") && report.contains("ConnectionRefused"), "{report}");

    fixture.send(Input::GoInsecure);
    fixture.expect_commands(&["load tab-1 http://b.test/"]);
    let request = browser_net::RequestInfo::document(url("http://b.test/x"));
    assert_eq!(fixture.services.policy.evaluate(&request), browser_net::Decision::Allow);
    fixture.fail(1, "http://b.test/", LoadError::ConnectionRefused);
    let tab = fixture.wait_for_tab(|tab| tab.error.is_some());
    assert!(!tab.can_go_insecure);

    fixture.send(Input::Back);
    fixture.expect_commands(&["load tab-1 https://a.test/ replace"]);
    fixture.arrive(1, "https://a.test/");
    let tab = fixture.wait_for_tab(|tab| tab.error.is_none() && tab.state == LoadState::Complete);
    assert_eq!(tab.url.as_deref(), Some("https://a.test/"));
}

#[test]
fn without_a_network_the_error_says_so() {
    let fixture = Fixture::started();
    fixture.send(Input::SetNetwork(NetworkFacts::default()));
    fixture.fail(1, "https://home.test/", LoadError::UnknownHost);
    fixture.wait_for_tab(|tab| tab.error == Some(LoadError::Offline));
    // In a tab that is opened later, too.
    fixture.send(Input::OpenInTab { text: "a.test".into(), private: false, background: false });
    fixture.fail(2, "https://a.test/", LoadError::UnknownHost);
    fixture.wait_for_tab(|tab| tab.id == 2 && tab.error == Some(LoadError::Offline));
}

#[test]
fn loads_that_end_without_a_word_are_noticed() {
    let fixture = Fixture::started();
    fixture.page(1, PageEvent::Started { url: "https://home.test/".into() });
    fixture.page(1, PageEvent::Ended { success: false });
    fixture.wait_for_tab(|tab| tab.error == Some(LoadError::Unknown));
}

#[test]
fn back_leads_from_the_first_page_to_the_start_page_and_out() {
    let fixture = Fixture::at_home();
    fixture.open(1, "https://a.test/");
    fixture.send(Input::Back);
    fixture.expect_commands(&["activate nothing"]);
    let tab = fixture.wait_for_tab(|tab| tab.home);
    assert!(!tab.can_go_back && tab.can_go_forward && !tab.closes_on_back);
    fixture.send(Input::Back);
    fixture.send(Input::Forward);
    fixture.expect_commands(&["activate tab-1"]);
    let tab = fixture.wait_for_tab(|tab| !tab.home);
    assert!(tab.can_go_back);
}

#[test]
fn a_panic_leaves_a_working_browser() {
    let fixture = Fixture::at_home();
    fixture.send(Input::Open(PANIC_TEST.into()));
    assert_eq!(fixture.note(), CONTAINED);
    fixture.open(1, "https://a.test/");
}

#[test]
fn a_browser_that_keeps_crashing_starts_without_the_last_page() {
    let directory = tempfile::tempdir().unwrap();
    let mut session = SessionManager::default();
    let tab = session.open(true);
    let urls = vec![url("https://example.com/a")];
    session.apply(tab, TabInput::HistoryChanged { urls, current: 0 }).unwrap();
    session.snapshot().save(&directory.path().join("session.json")).unwrap();
    let launch = directory.path().join("launch");
    while !LaunchGuard::begin(&launch).is_crash_loop() {}
    let fixture = Fixture::start_in(directory, |_| {});
    fixture.expect_commands(&["activate nothing"]);
    fixture.wait_for_tab(|tab| tab.home);
    assert!(fixture.note().contains("unexpectedly"));
    fixture.send(Input::SetVisible(false));
    fixture.expect_commands(&["SetVisible"]);
    fixture.send(Input::Back);
    fixture.expect_commands(&["activate tab-1", "load tab-1 https://example.com/a"]);
    assert!(!LaunchGuard::begin(launch).is_crash_loop());
}

#[test]
fn the_start_page_covers_the_page() {
    let fixture = Fixture::at_home();
    let tab = fixture.wait_for_tab(|tab| tab.home);
    assert!(!tab.can_go_back && !tab.can_go_forward && !tab.closes_on_back);
    fixture.open(1, "https://a.test/");
    fixture.send(Input::Home);
    fixture.expect_commands(&["activate nothing"]);
    let tab = fixture.wait_for_tab(|tab| tab.home);
    assert!(tab.can_go_back);
    fixture.send(Input::Home);
    fixture.send(Input::Back);
    fixture.expect_commands(&["activate tab-1"]);
    fixture.wait_for_tab(|tab| !tab.home);
    // The address does the same as the button, and there is always a tab.
    fixture.send(Input::Open("about:home".into()));
    fixture.expect_commands(&["activate nothing"]);
    fixture.open(1, "https://b.test/");
    fixture.send(Input::CloseActiveTab);
    fixture.expect_commands(&["close tab-1", "activate tab-2"]);
    fixture.wait_for_tab(|tab| tab.id == 2 && tab.home);
}

#[test]
fn back_leads_to_the_tab_that_a_link_came_from() {
    let fixture = Fixture::at_home();
    fixture.open(1, "https://a.test/");
    let link = |background| Input::OpenLink { url: "https://b.test/".into(), background };
    fixture.send(link(false));
    fixture.expect_commands(&["activate tab-2", "load tab-2 https://b.test/"]);
    fixture.wait_for_tab(|tab| tab.id == 2 && tab.closes_on_back);
    fixture.send(Input::Back);
    fixture.expect_commands(&["close tab-2", "activate tab-1"]);
    fixture.send(link(true));
    fixture.expect_commands(&["load tab-3 https://b.test/"]);
    let state = fixture.wait_for_state(|state| state.tabs.len() == 2);
    assert_eq!(state.active_tab.unwrap().id, 1);
}

#[test]
fn a_stopped_page_can_be_tried_again() {
    let fixture = Fixture::at_home();
    fixture.send(Input::Open("https://slow.test/".into()));
    fixture.expect_commands(&["activate tab-1", "load tab-1 https://slow.test/"]);
    fixture.wait_for_tab(|tab| tab.state == LoadState::Loading);
    fixture.send(Input::Stop);
    fixture.expect_commands(&["Stop"]);
    fixture.page(1, PageEvent::Ended { success: false });
    fixture.wait_for_tab(|tab| tab.error == Some(LoadError::Stopped));
    fixture.send(Input::Reload);
    fixture.expect_commands(&["load tab-1 https://slow.test/"]);
    fixture.arrive(1, "https://slow.test/");
    fixture.send(Input::Reload);
    fixture.expect_commands(&["Reload"]);
}

#[test]
fn a_tab_can_jump_through_its_history() {
    let fixture = Fixture::started();
    fixture.history(1, &["https://a.test/", "https://b.test/", "https://c.test/"], 1);
    let (reply, answer) = mpsc::channel();
    fixture.send(Input::TabHistory(reply));
    let entries = answer.recv_timeout(TIMEOUT).unwrap();
    let entries: Vec<_> = entries.iter().map(|entry| (entry.url.as_str(), entry.steps)).collect();
    assert_eq!(entries, [("https://c.test/", 1), ("https://b.test/", 0), ("https://a.test/", -1)]);
    fixture.send(Input::GoBy(-1));
    fixture.expect_commands(&["go tab-1 0"]);
}

#[test]
fn searches_and_internal_pages_have_their_own_ways() {
    let fixture = Fixture::at_home();
    let search = |engine: &str| Input::SearchWith { engine: engine.into(), text: "a.test".into() };
    fixture.send(search("Wikipedia"));
    fixture.expect_commands(&["activate tab-1"]);
    let load = fixture.commands.recv_timeout(TIMEOUT).unwrap();
    assert!(load.contains("wikipedia.org") && load.contains("a.test"), "{load}");
    fixture.send(search("Nobody"));
    assert!(fixture.note().contains("not available"));
    for (address, page) in [
        ("about:perf", "Performance"),
        ("about:adblock", "Adblock"),
        ("about:version", "Version"),
        ("about:settings", "Settings"),
        ("about:inspector", "Inspector"),
    ] {
        fixture.send(Input::Open(address.into()));
        assert_eq!(fixture.note(), format!("page {page}"));
    }
}

#[test]
fn saved_pages_open_without_the_network() {
    let fixture = Fixture::at_home();
    fixture.send(Input::SavePage);
    fixture.open(1, "https://a.test/");
    fixture.send(Input::SavePage);
    assert!(fixture.note().starts_with("Saving"));
    assert!(fixture.note().ends_with("Title"));
    let pages = fixture.services.storage.saved_pages().unwrap();
    assert_eq!((pages.len(), pages[0].url.as_str()), (1, "https://a.test/"));

    fixture.send(Input::OpenSaved(pages[0].id));
    fixture.expect_commands(&["activate tab-2"]);
    let shown = fixture.commands.recv_timeout(TIMEOUT).unwrap();
    assert!(shown.starts_with("saved tab-2 https://a.test/ "), "{shown}");
    assert!(shown.contains("Many words, in one article."));
    fixture.services.storage.clear_browsing_data().unwrap();
    let document = "file:///data/shown/1.html";
    fixture.page(2, PageEvent::Location { url: document.into() });
    fixture.engine(EngineEvent::Visited { tab: TabId(2), url: url(document) });
    let tab = fixture.wait_for_tab(|tab| tab.id == 2 && tab.offline);
    assert_eq!((tab.state, tab.host.as_str()), (LoadState::Complete, "a.test"));
    assert_eq!(fixture.services.storage.history("", 5, 0).unwrap(), []);
    fixture.send(Input::OpenSaved(99));
    assert!(fixture.note().contains("no longer"));

    fixture.send(Input::NewTab { private: true });
    fixture.expect_commands(&["activate tab-3"]);
    fixture.open_privately(3, "https://b.test/");
    fixture.send(Input::SavePage);
    assert!(fixture.note().contains("private"));
}

#[test]
fn chosen_data_is_deleted_and_the_rest_stays() {
    let fixture = Fixture::at_home();
    fixture.open(1, "https://a.test/");
    fixture.services.saved.add("https://a.test/", "A", "a").unwrap();
    let options = ClearOptions { cache: true, saved_pages: true, ..Default::default() };
    fixture.send(Input::ClearData(options));
    fixture.expect_commands(&["clear false true"]);
    assert!(fixture.note().contains("deleted"));
    let storage = &fixture.services.storage;
    assert!(storage.saved_pages().unwrap().is_empty());
    assert_eq!(storage.history("", 5, 0).unwrap().len(), 1);
    fixture.send(Input::ClearData(ClearOptions { history: true, ..Default::default() }));
    fixture.expect_commands(&["clear false false"]);
    fixture.note();
    assert_eq!(storage.history("", 5, 0).unwrap(), []);
}

#[test]
fn burning_leaves_only_what_was_kept_on_purpose() {
    let fixture = Fixture::at_home();
    fixture.open(1, "https://a.test/");
    fixture.services.storage.add_bookmark("https://a.test/", "A", None, &[]).unwrap();
    fixture.send(Input::NewTab { private: true });
    fixture.expect_commands(&["activate tab-2"]);
    fixture.send(Input::BurnPrivate);
    fixture.expect_commands(&["close tab-2", "activate tab-1", "ClearPrivateData"]);
    assert!(fixture.note().contains("Private"));
    assert_eq!(fixture.services.storage.history("", 5, 0).unwrap().len(), 1);

    fixture.send(Input::Burn);
    fixture.expect_commands(&["close tab-1", "activate tab-3", "clear true true"]);
    assert!(fixture.note().starts_with("Burned"));
    let state = fixture.wait_for_state(|state| state.tabs.len() == 1 && state.tabs[0].id == 3);
    assert!(!state.can_undo_close && state.active_tab.unwrap().home);
    let storage = &fixture.services.storage;
    assert_eq!(storage.history("", 5, 0).unwrap(), []);
    assert!(storage.is_bookmarked("https://a.test/").unwrap());
    let session = std::fs::read_to_string(fixture.directory.path().join("session.json")).unwrap();
    assert!(!session.contains("a.test"), "{session}");
}

#[test]
fn blocked_ads_are_counted_for_good() {
    let fixture = Fixture::at_home();
    let blocked = |is_ad| EngineEvent::RequestBlocked {
        tab: Some(TabId(1)),
        url: url("https://ads.test/"),
        reason: "ad".into(),
        is_ad,
    };
    fixture.engine(blocked(true));
    fixture.engine(blocked(false));
    let state = fixture.wait_for_state(|state| state.blocked_total == 1);
    assert_eq!((state.saved_bytes, state.saved_millis), (40_000, 50));
    fixture.send(Input::SetVisible(false));
    fixture.expect_commands(&["SetVisible"]);
    fixture.send(Input::Find("x".into()));
    fixture.commands.recv_timeout(TIMEOUT).unwrap();
    assert_eq!(fixture.services.storage.counter("blocked").unwrap(), 1);
}

#[test]
fn developer_tools_record_only_normal_tabs() {
    let fixture = Fixture::at_home();
    fixture
        .services
        .change_config(|config| Ok(BrowserConfig { developer_tools: true, ..config.clone() }))
        .unwrap();
    fixture.send(Input::ConfigChanged);
    fixture.expect_commands(&["configure Off Some(true) true"]);
    fixture.send(Input::NewTab { private: true });
    fixture.expect_commands(&["activate tab-2"]);
    for tab in [1, 2] {
        let (level, message) = (browser_engine::ConsoleLevel::Error, format!("from {tab}"));
        fixture.engine(EngineEvent::Console { tab: TabId(tab), level, message });
    }
    fixture.send(Input::FindNext { forward: true });
    fixture.commands.recv_timeout(TIMEOUT).unwrap();
    let messages = fixture.services.console.messages();
    assert_eq!((messages.len(), messages[0].text.as_str()), (1, "from 1"));
}

#[test]
fn dark_pages_show_at_once() {
    let directory = tempfile::tempdir().unwrap();
    let fixture = Fixture::start_in(directory, |config| {
        config.homepage = HOME.into();
        config.theme = browser_core::Theme::Light;
    });
    fixture.expect_commands(&["activate tab-1"]);
    fixture.open(1, "https://a.test/");
    let change = |config: &BrowserConfig| Ok(BrowserConfig { force_dark: true, ..config.clone() });
    fixture.services.change_config(change).unwrap();
    fixture.send(Input::ConfigChanged);
    fixture.expect_commands(&["configure Off Some(true) false", "Reload"]);
    let page = url("https://a.test/");
    assert_eq!(fixture.services.extensions.for_page(&page).styles.len(), 1);
}

#[test]
fn popups_open_and_close_as_tabs() {
    let fixture = Fixture::started();
    let (tab, opener) = (fixture.tab_ids.next_id(), TabId(1));
    fixture.engine(EngineEvent::PopupOpened { tab, opener, url: None });
    fixture.expect_commands(&["activate tab-2"]);
    fixture.wait_for_state(|state| state.tabs.len() == 2);
    fixture.send(Input::CloseActiveTab);
    fixture.expect_commands(&["close tab-2", "activate tab-1"]);
    fixture.send(Input::CloseActiveTab);
    fixture.expect_commands(&["close tab-1", "activate tab-3", "load tab-3 https://home.test/"]);
}

#[test]
fn restored_tabs_load_only_when_shown() {
    let directory = tempfile::tempdir().unwrap();
    let session_path = directory.path().join("session.json");
    let mut session = SessionManager::default();
    for path in ["a", "b"] {
        let tab = session.open(true);
        let urls = vec![url(&format!("https://example.com/{path}"))];
        session.apply(tab, TabInput::HistoryChanged { urls, current: 0 }).unwrap();
    }
    session.snapshot().save(&session_path).unwrap();
    let fixture = Fixture::start_in(directory, |_| {});
    fixture.expect_commands(&["activate tab-2", "load tab-2 https://example.com/b"]);

    // Going to the background saves at once.
    fixture.send(Input::SetVisible(false));
    fixture.expect_commands(&["SetVisible"]);
    fixture.send(Input::CloseActiveTab);
    fixture.expect_commands(&["close tab-2", "activate tab-1", "load tab-1 https://example.com/a"]);
    let saved = SessionSnapshot::load(&session_path).unwrap().unwrap();
    assert_eq!((saved.tabs.len(), saved.active), (2, Some(1)));
}

#[test]
fn messages_reach_the_listener_even_after_it_misbehaves() {
    let fixture = Fixture::started();
    fixture.engine(EngineEvent::Failed { reason: "bug".into() });
    assert_eq!(fixture.note(), "bug");
    fixture.send(Input::Open("javascript:alert(1)".into()));
    assert!(fixture.note().contains("javascript"));
}

#[test]
fn choices_for_a_site_are_remembered() {
    let fixture = Fixture::started();
    fixture.arrive(1, "https://www.site.test/a");
    fixture.send(Input::SetZoom(150));
    fixture.expect_commands(&["SetZoom"]);
    fixture.send(Input::SetDesktopMode(true));
    fixture.expect_commands(&["SetDesktopMode", "Reload"]);
    fixture.send(Input::SetShield(false));
    fixture.expect_commands(&["configure Off Some(true) false", "Reload"]);
    let info = fixture.wait_for_tab(|tab| tab.zoom_percent == 150 && !tab.shield_enabled);
    assert!(info.desktop_mode);

    // Leaving the site by a link ends them, and coming back brings them back.
    fixture.arrive(1, "https://other.test/");
    fixture.expect_commands(&["SetZoom", "SetDesktopMode", "Reload"]);
    fixture.wait_for_tab(|tab| tab.zoom_percent == 100 && tab.shield_enabled);
    fixture.send(Input::Open("site.test/b".into()));
    fixture.expect_commands(&["activate tab-1", "load tab-1 https://site.test/b desktop zoom 1.5"]);
    let stored = fixture.services.storage.site_settings("site.test").unwrap();
    assert!(stored.shield_exempt && stored.desktop_mode);
}

#[test]
fn private_tabs_leave_no_trace() {
    let fixture = Fixture::started();
    fixture.arrive(1, "https://normal.test/");
    fixture.send(Input::OpenInTab { text: "secret.test".into(), private: true, background: false });
    fixture.expect_commands(&["activate tab-2", "load tab-2 https://secret.test/ private"]);
    fixture.arrive(2, "https://secret.test/");
    fixture.wait_for_tab(|tab| tab.private && tab.state == LoadState::Complete);
    fixture.send(Input::SetShield(false));
    fixture.expect_commands(&["configure Off Some(true) false", "Reload"]);
    fixture.wait_for_tab(|tab| !tab.shield_enabled);
    let prompt = browser_engine::Prompt::Permission(browser_engine::Permission::Geolocation);
    fixture.engine(EngineEvent::Prompt { tab: TabId(2), id: 1, prompt });
    assert!(fixture.prompts.recv_timeout(TIMEOUT).unwrap().private);
    fixture.send(Input::AnswerPrompt(1, PromptAnswer::Permission { allow: true, remember: true }));
    fixture.expect_commands(&["answer 1 Allow(true)"]);
    fixture.send(Input::SetVisible(false));
    fixture.expect_commands(&["SetVisible"]);
    fixture.arrive(2, "https://secret.test/");
    fixture.send(Input::UpdateThumbnail);
    let is_pictured = |tab: &TabSummary| tab.id == 2 && tab.thumbnail_version > 0;
    fixture.wait_for_state(|state| state.tabs.iter().any(is_pictured));
    assert!(fixture.services.thumbnails.get(TabId(2)).is_some());

    fixture.send(Input::CloseActiveTab);
    fixture.expect_commands(&["close tab-2", "activate tab-1", "ClearPrivateData"]);
    let state = fixture.wait_for_state(|state| state.tabs.len() == 1);
    assert!(!state.can_undo_close);

    let storage = &fixture.services.storage;
    let visited: Vec<_> =
        storage.history("", 10, 0).unwrap().into_iter().map(|item| item.url).collect();
    assert_eq!(visited, ["https://normal.test/"]);
    assert_eq!(storage.permissions().unwrap(), []);
    assert_eq!(storage.changed_sites().unwrap(), []);
    assert!(fixture.services.blocker.protects(&url("https://secret.test/")));
    // Everything in the profile, whatever the format.
    for entry in walk(fixture.directory.path()) {
        let bytes = std::fs::read(&entry).unwrap();
        let found = bytes.windows(6).any(|window| window == b"secret");
        assert!(!found, "{}", entry.display());
    }
}

#[test]
fn the_shields_of_a_site_can_be_chosen_one_by_one() {
    let fixture = Fixture::started();
    fixture.arrive(1, "https://www.site.test/a");
    let info = fixture.wait_for_tab(|tab| tab.host == "www.site.test");
    let general = ShieldChoices {
        up: true,
        blocking: Blocking::Standard,
        https_upgrade: true,
        block_scripts: false,
        block_fingerprinting: true,
        block_notices: false,
    };
    assert_eq!(info.shields, general);

    let chosen = ShieldChoices {
        blocking: Blocking::Aggressive,
        block_scripts: true,
        block_fingerprinting: false,
        ..general
    };
    fixture.send(Input::SetShields(chosen));
    fixture.expect_commands(&["configure Off Some(true) false", "Reload"]);
    fixture.wait_for_tab(|tab| tab.shields == chosen);
    let services = &fixture.services;
    let rules = services.page_rules(&services.config());
    assert_eq!((rules.uncloak, rules.scriptless), (true, vec!["site.test".to_owned()]));
    assert_eq!(services.exact_sites(), ["site.test"]);
    let stored = services.storage.site_settings("site.test").unwrap();
    assert_eq!(stored.https_upgrade, None, "what does not differ follows the general choice");

    // Back to the general choices, nothing is left.
    fixture.send(Input::SetShields(general));
    fixture.expect_commands(&["configure Off Some(true) false", "Reload"]);
    fixture.wait_for_tab(|tab| tab.shields == general);
    assert_eq!(services.storage.changed_sites().unwrap(), []);
}

#[test]
fn youtube_is_only_changed_where_the_shield_is_up() {
    let fixture = Fixture::started();
    let services = &fixture.services;
    let rules = || services.page_rules(&services.config());
    let all = ["www.youtube.com", "m.youtube.com", "music.youtube.com", "www.youtube-nocookie.com"];
    assert_eq!(rules().youtube_ads, all);
    assert_eq!(rules().youtube_promoted, all);
    assert!(rules().youtube_shorts.is_empty() && rules().youtube_members.is_empty());

    fixture.arrive(1, "https://m.youtube.com/watch?v=x");
    fixture.wait_for_tab(|tab| tab.host == "m.youtube.com");
    fixture.send(Input::SetShield(false));
    fixture.expect_commands(&["configure Off Some(true) false", "Reload"]);
    assert!(!rules().youtube_ads.contains(&"m.youtube.com".to_owned()));
    assert_eq!(rules().youtube_ads.len(), 3);

    let change = |config: &BrowserConfig| {
        Ok(BrowserConfig { hide_shorts: true, block_ads: false, ..config.clone() })
    };
    services.change_config(change).unwrap();
    assert!(rules().youtube_ads.is_empty());
    assert_eq!(rules().youtube_shorts.len(), 3);
}

#[test]
fn a_page_knows_whom_it_could_not_reach() {
    let fixture = Fixture::started();
    fixture.arrive(1, "https://a.test/");
    for address in ["https://ads.test/1", "https://ads.test/2", "https://track.test/"] {
        fixture.engine(EngineEvent::RequestBlocked {
            tab: Some(TabId(1)),
            url: url(address),
            reason: "ad".into(),
            is_ad: true,
        });
    }
    let hosts = || {
        let (reply, answer) = std::sync::mpsc::channel();
        fixture.send(Input::BlockedHosts(reply));
        answer.recv_timeout(TIMEOUT).unwrap()
    };
    assert_eq!(hosts(), [("ads.test".to_owned(), 2), ("track.test".to_owned(), 1)]);
    fixture.arrive(1, "https://b.test/");
    assert_eq!(hosts(), []);
}

#[test]
fn a_site_can_be_made_to_forget() {
    let fixture = Fixture::started();
    fixture.arrive(1, "https://www.site.test/a");
    fixture.send(Input::ClearSite);
    fixture.expect_commands(&["clear site www.site.test", "Reload"]);
    assert!(fixture.note().contains("www.site.test"));
}

fn walk(directory: &std::path::Path) -> Vec<PathBuf> {
    let entries = std::fs::read_dir(directory).unwrap().map(|entry| entry.unwrap().path());
    entries.flat_map(|path| if path.is_dir() { walk(&path) } else { vec![path] }).collect()
}

#[test]
fn permissions_are_asked_once() {
    let fixture = Fixture::started();
    let prompt = || browser_engine::Prompt::Permission(browser_engine::Permission::Geolocation);
    fixture.engine(EngineEvent::Prompt { tab: TabId(1), id: 1, prompt: prompt() });
    let asked = fixture.prompts.recv_timeout(TIMEOUT).unwrap();
    assert_eq!(asked.host.as_deref(), Some("home.test"));
    assert_eq!(asked.kind, PromptKind::Permission { permission: Permission::Geolocation });
    fixture.send(Input::AnswerPrompt(1, PromptAnswer::Permission { allow: false, remember: true }));
    fixture.expect_commands(&["answer 1 Allow(false)"]);
    fixture.engine(EngineEvent::Prompt { tab: TabId(1), id: 2, prompt: prompt() });
    fixture.expect_commands(&["answer 2 Allow(false)"]);
    assert!(fixture.prompts.try_recv().is_err());
}

#[test]
fn links_to_other_apps_need_consent() {
    let fixture = Fixture::started();
    let link = || url("tel:+4930123");
    fixture.engine(EngineEvent::ForeignLink { tab: TabId(1), url: link(), is_wanted: true });
    // A page cannot pile up questions.
    fixture.engine(EngineEvent::ForeignLink { tab: TabId(1), url: link(), is_wanted: true });
    let prompt = fixture.prompts.recv_timeout(TIMEOUT).unwrap();
    let PromptKind::ExternalLink { target, .. } = &prompt.kind else { unreachable!() };
    assert_eq!(target, "+4930123");
    // Not the engine's business.
    fixture.send(Input::AnswerPrompt(prompt.id, PromptAnswer::Accept));
    fixture.engine(EngineEvent::ForeignLink { tab: TabId(1), url: link(), is_wanted: true });
    let second = fixture.prompts.recv_timeout(TIMEOUT).unwrap();
    assert_ne!(second.id, prompt.id);
    fixture.send(Input::NewTab { private: false });
    fixture.expect_commands(&["activate tab-2"]);
    assert_eq!(fixture.note(), format!("dismissed {}", second.id));
}

#[test]
fn ads_cannot_ask_to_open_another_app() {
    let fixture = Fixture::started();
    let link = |address: &str, is_wanted| EngineEvent::ForeignLink {
        tab: TabId(1),
        url: url(address),
        is_wanted,
    };
    fixture.engine(link("market://details?id=com.example.game", false));
    fixture.engine(link("intent://x#Intent;scheme=market;package=com.example.game;end", false));
    // A shop needs a moment to get a payment ready.
    fixture.engine(link("upi://pay?pa=shop@bank", false));
    let prompt = fixture.prompts.recv_timeout(TIMEOUT).unwrap();
    let PromptKind::ExternalLink { scheme, .. } = &prompt.kind else { unreachable!() };
    assert_eq!(scheme, "upi", "the first question is not about the ads");
}

#[test]
fn tabs_out_of_sight_give_up_their_pages() {
    let fixture = Fixture::start_in(tempfile::tempdir().unwrap(), |config| {
        config.max_live_tabs = 2;
    });
    fixture.expect_commands(&["activate tab-1", "load tab-1 https://home.test/"]);
    for (tab, name) in [(1, "a"), (2, "b"), (3, "c")] {
        if tab > 1 {
            let text = format!("{name}.test");
            fixture.send(Input::OpenInTab { text, private: false, background: false });
            let load = format!("load tab-{tab} https://{name}.test/");
            fixture.expect_commands(&[&format!("activate tab-{tab}"), &load]);
        }
        fixture.arrive(tab, &format!("https://{name}.test/"));
    }
    fixture.expect_commands(&["close tab-1"]);
    let state = fixture.wait_for_state(|state| state.tabs.iter().any(|tab| tab.hibernated));
    assert_eq!(
        state.tabs.iter().map(|tab| tab.hibernated).collect::<Vec<_>>(),
        [true, false, false]
    );
    fixture.send(Input::TrimMemory(MemoryPressure::Critical));
    fixture.expect_commands(&["close tab-2"]);
    fixture.send(Input::Switch { forward: false });
    fixture.expect_commands(&["activate tab-2", "load tab-2 https://b.test/"]);
}

#[test]
fn going_back_names_the_pages_correctly() {
    let fixture = Fixture::started();
    let (north, south) = ("https://a.test/north", "https://a.test/south");
    fixture.arrive_titled(1, &[north], 0, "North");
    fixture.arrive_titled(1, &[north, south], 1, "South");
    // A page that the engine had kept: it does not repeat the title.
    fixture.page(1, PageEvent::Started { url: north.into() });
    fixture.page(1, PageEvent::Location { url: north.into() });
    let (urls, title) = (vec![url(north), url(south)], Some("North".to_owned()));
    fixture.engine(EngineEvent::HistoryChanged {
        tab: TabId(1),
        urls,
        current: 0,
        title,
        state: None,
    });
    let tab = fixture.wait_for_tab(|tab| tab.can_go_forward && tab.title.is_some());
    assert_eq!((tab.url.as_deref(), tab.title.as_deref()), (Some(north), Some("North")));
    let found = fixture.services.storage.suggestions("a.test", 5).unwrap();
    let mut titles: Vec<_> = found.iter().filter_map(|item| item.title.as_deref()).collect();
    titles.sort_unstable();
    assert_eq!(titles, ["North", "South"]);
}

#[test]
fn a_search_ends_even_if_a_result_comes_late() {
    let fixture = Fixture::started();
    let result = EngineEvent::FindResult { tab: TabId(1), current: 1, total: 3 };
    fixture.send(Input::Find("whale".into()));
    fixture.engine(result.clone());
    fixture.wait_for_state(|state| state.find.is_some_and(|find| find.total == 3));
    fixture.send(Input::Find(String::new()));
    fixture.engine(result);
    fixture.send(Input::OpenInTab { text: "a.test".into(), private: false, background: true });
    let state = fixture.wait_for_state(|state| state.tabs.len() == 2);
    assert_eq!(state.find, None);
}

#[test]
fn closed_tabs_come_back() {
    let fixture = Fixture::started();
    fixture.arrive(1, "https://home.test/");
    fixture.send(Input::OpenInTab { text: "a.test".into(), private: false, background: true });
    fixture.expect_commands(&["load tab-2 https://a.test/"]);
    fixture.send(Input::Close(TabId(2)));
    fixture.expect_commands(&["close tab-2", "activate tab-1"]);
    fixture.wait_for_state(|state| state.can_undo_close);
    fixture.send(Input::UndoClose);
    fixture.expect_commands(&["activate tab-3", "load tab-3 https://a.test/"]);
}

#[test]
fn articles_open_in_the_reader() {
    let fixture = Fixture::started();
    fixture.arrive(1, "https://news.test/today");
    fixture.send(Input::ToggleReader);
    fixture.expect_commands(&["ShowReader"]);
    let document = "file:///data/shown/1.html";
    fixture.page(1, PageEvent::Started { url: document.into() });
    fixture.page(1, PageEvent::Location { url: document.into() });
    fixture.history(1, &[document], 0);
    fixture.page(1, PageEvent::Ended { success: true });
    let tab = fixture.wait_for_tab(|tab| tab.reader_active && tab.state == LoadState::Complete);
    assert_eq!(tab.url.as_deref(), Some("https://news.test/today"));
    fixture.send(Input::ToggleReader);
    fixture.expect_commands(&["load tab-1 https://news.test/today replace"]);
    fixture.wait_for_tab(|tab| !tab.reader_active);
}

#[test]
fn settings_apply_at_once_and_are_saved() {
    let fixture = Fixture::started();
    let page = url("http://site.test/");
    let request = browser_net::RequestInfo::document(page.clone());
    let is_upgraded =
        || matches!(fixture.services.policy.evaluate(&request), browser_net::Decision::Upgrade(_));
    assert!(is_upgraded());
    let mut settings = Settings::from(&fixture.services.config());
    settings.https_only = false;
    settings.block_ads = false;
    settings.theme = Theme::Amoled;
    settings.homepage = "https://new.test/".into();
    fixture.services.change_config(|config| Ok(settings.clone().apply_to(config))).unwrap();
    fixture.send(Input::ConfigChanged);
    assert_eq!(fixture.note(), "settings Amoled");
    assert!(!is_upgraded() && !fixture.services.blocker.protects(&page));
    fixture.send(Input::Home);
    fixture.expect_commands(&[
        "configure Off Some(true) false",
        "activate tab-1",
        "load tab-1 https://new.test/",
    ]);

    settings.homepage = "no address".into();
    assert!(fixture.services.change_config(|config| Ok(settings.apply_to(config))).is_err());
    let saved = BrowserConfig::load(&fixture.directory.path().join("config.json")).unwrap();
    assert_eq!(saved.homepage, "https://new.test/");
}

#[test]
fn downloads_run_and_are_recorded() {
    use std::io::{Read, Write};
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = server.local_addr().unwrap();
    std::thread::spawn(move || {
        for stream in server.incoming() {
            let mut stream = stream.unwrap();
            let _ = stream.read(&mut [0; 4096]);
            let _ = stream.write_all(
                b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: 5\r\n\
                  Connection: close\r\n\r\nhello",
            );
        }
    });
    let fixture = Fixture::started();
    fixture.send(Input::StartDownload(format!("http://{address}/notes.txt")));
    assert_eq!(fixture.note(), "Downloading notes.txt");
    let wait_for = |state: DownloadState| loop {
        let mut downloads = fixture.downloads.recv_timeout(TIMEOUT).unwrap();
        if downloads.first().is_some_and(|download| download.state == state) {
            return downloads.remove(0);
        }
    };
    let download = wait_for(DownloadState::Finished);
    assert_eq!((download.received, download.total), (5, Some(5)));
    assert_eq!(std::fs::read_to_string(&download.path).unwrap(), "hello");
    let id = DownloadId(download.id as i64);
    fixture.send(Input::DownloadSaved(id, "content://1".into()));
    wait_for(DownloadState::Saved);
    assert!(!std::path::Path::new(&download.path).exists());
    let recorded = fixture.services.storage.downloads().unwrap();
    assert_eq!(recorded[0].public_uri.as_deref(), Some("content://1"));

    fixture.send(Input::StartDownload("data:,x".into()));
    assert!(fixture.note().contains("web"));
}

/// Whoever pauses and continues quickly must not see the end of the first connection as the
/// failure of the second.
#[test]
fn late_news_of_an_earlier_attempt_change_nothing() {
    // Takes connections and never answers.
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = server.local_addr().unwrap();
    let fixture = Fixture::started();
    fixture.send(Input::StartDownload(format!("http://{address}/slow.bin")));
    // Changes that follow each other quickly arrive as one.
    let wait_for = |state| loop {
        let downloads = fixture.downloads.recv_timeout(TIMEOUT).unwrap();
        if let Some(download) = downloads.first() {
            if download.state == state {
                return DownloadId(download.id as i64);
            }
            assert_ne!(download.state, DownloadState::Failed);
        }
    };
    let id = wait_for(DownloadState::Running);
    fixture.send(Input::PauseDownload(id));
    wait_for(DownloadState::Paused);
    fixture.send(Input::ResumeDownload(id));
    wait_for(DownloadState::Running);
    let ended = |attempt| Input::Download(id, attempt, Report::Ended(Err("cut off".into())));
    fixture.send(ended(1));
    // A failed download could not be paused.
    fixture.send(Input::PauseDownload(id));
    wait_for(DownloadState::Paused);
    fixture.send(Input::ResumeDownload(id));
    wait_for(DownloadState::Running);
    fixture.send(ended(3));
    wait_for(DownloadState::Failed);
}

/// Every order of taps has to lead to the whole file, and nothing may end the controller.
#[test]
fn many_downloads_survive_rapid_taps() {
    use std::io::{Read, Write};
    const SIZE: usize = 400_000;
    let content: Vec<u8> = (0..SIZE).map(|at| (at * 31 + at / 1000) as u8).collect();
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = server.local_addr().unwrap();
    let served = content.clone();
    std::thread::spawn(move || {
        for stream in server.incoming() {
            let (mut stream, content) = (stream.unwrap(), served.clone());
            std::thread::spawn(move || {
                let mut head = [0; 4096];
                let length = stream.read(&mut head).unwrap_or(0);
                let head = String::from_utf8_lossy(&head[..length]).to_lowercase();
                let start = head
                    .split_once("range: bytes=")
                    .and_then(|(_, rest)| rest.split('-').next()?.parse::<usize>().ok())
                    .unwrap_or(0);
                let status = if start == 0 {
                    "200 OK".to_owned()
                } else {
                    format!("206 Partial\r\nContent-Range: bytes {start}-{}/{SIZE}", SIZE - 1)
                };
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status}\r\nETag: \"1\"\r\nContent-Length: {}\r\n\
                     Connection: close\r\n\r\n",
                    SIZE - start
                );
                for part in content[start..].chunks(20_000) {
                    if stream.write_all(part).is_err() {
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(5));
                }
            });
        }
    });
    let fixture = Fixture::started();
    const FILES: i64 = 8;
    for number in 0..FILES {
        fixture.send(Input::StartDownload(format!("http://{address}/{number}.bin")));
    }
    // From several threads, as notifications, the list and the network act at the same time.
    std::thread::scope(|scope| {
        for thread in 0..4_i64 {
            let inputs = fixture.inputs.clone();
            scope.spawn(move || {
                for round in 0..150_i64 {
                    let id = DownloadId(1 + (round * 7 + thread) % FILES);
                    let input = match (round + thread) % 5 {
                        0 | 1 => Input::PauseDownload(id),
                        // The last two are taken away in the middle.
                        4 if id.0 > FILES - 2 && round > 100 => Input::RemoveDownload(id),
                        _ => Input::ResumeDownload(id),
                    };
                    let _ = inputs.send(input);
                    std::thread::sleep(Duration::from_millis(1));
                }
            });
        }
    });
    for id in [FILES - 1, FILES] {
        fixture.send(Input::RemoveDownload(DownloadId(id)));
    }
    for id in 1..=FILES - 2 {
        fixture.send(Input::ResumeDownload(DownloadId(id)));
    }
    let done = loop {
        let downloads = fixture.downloads.recv_timeout(TIMEOUT).unwrap();
        assert!(
            downloads.iter().all(|it| it.state != DownloadState::Failed),
            "taps are no failure: {downloads:?}"
        );
        if downloads.len() == FILES as usize - 2
            && downloads.iter().all(|it| it.state == DownloadState::Finished)
        {
            break downloads;
        }
    };
    for download in done {
        assert!(
            std::fs::read(&download.path).unwrap() == content,
            "{} differs",
            download.file_name
        );
    }
}

#[test]
fn answers_that_are_files_are_kept_by_the_engine() {
    let fixture = Fixture::at_home();
    fixture.open(1, "https://a.test/");
    let file = |tab: u64, body: u64| EngineEvent::DownloadRequested {
        tab: TabId(tab),
        url: url("https://a.test/file"),
        file_name: "report.pdf".into(),
        mime: Some("application/pdf".into()),
        total: Some(15),
        tag: Some("\"v1\"".into()),
        body: Some(body),
    };
    fixture.page(1, PageEvent::Started { url: "https://a.test/file".into() });
    fixture.engine(file(1, 7));
    fixture.expect_commands(&["save 7"]);
    assert_eq!(fixture.note(), "Downloading report.pdf");
    let download = loop {
        let mut downloads = fixture.downloads.recv_timeout(TIMEOUT).unwrap();
        if downloads.first().is_some_and(|it| it.state == DownloadState::Finished) {
            break downloads.remove(0);
        }
    };
    assert_eq!((download.received, download.file_name.as_str()), (15, "report.pdf"));
    let tab = fixture.wait_for_tab(|tab| tab.state == LoadState::Complete);
    assert_eq!(tab.url.as_deref(), Some("https://a.test/"), "the page stays");

    // A tab that was opened for the file only is of no use.
    let link = Input::OpenLink { url: "https://a.test/file".into(), background: false };
    fixture.send(link);
    fixture.expect_commands(&["activate tab-2", "load tab-2 https://a.test/file"]);
    fixture.engine(file(2, 8));
    fixture.expect_commands(&["close tab-2", "activate tab-1", "save 8"]);
    fixture.engine(file(2, 9));
    fixture.expect_commands(&["DropBody"]);
}

/// The engine can have the head of an answer only.
#[test]
fn files_without_an_answer_are_asked_for_again() {
    let fixture = Fixture::at_home();
    fixture.open(1, "https://a.test/");
    let file = |url: &str| EngineEvent::DownloadRequested {
        tab: TabId(1),
        url: Url::parse(url).unwrap(),
        file_name: "report.pdf".into(),
        mime: None,
        total: None,
        tag: None,
        body: None,
    };
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    fixture.engine(file(&format!("http://{}/report.pdf", server.local_addr().unwrap())));
    assert_eq!(fixture.note(), "Downloading report.pdf");
    server.accept().unwrap();
    // Nobody can be asked for what a page made itself, so the user hears of it.
    fixture.engine(file("blob:https://a.test/1"));
    assert!(fixture.note().contains("web"));
}

#[test]
fn pages_that_the_rules_refuse_say_so() {
    let fixture = Fixture::at_home();
    fixture.open(1, "https://a.test/");
    let refused = PageEvent::Refused { url: "https://bad.test/".into(), error: LoadError::Blocked };
    fixture.page(1, refused);
    fixture.page(1, PageEvent::Started { url: "https://bad.test/".into() });
    fixture.page(1, PageEvent::Ended { success: false });
    let tab = fixture.wait_for_tab(|tab| tab.error == Some(LoadError::Blocked));
    assert_eq!((tab.host.as_str(), tab.can_go_back), ("bad.test", true));
}

/// Going back has to work after that as well.
#[test]
fn a_page_comes_back_with_its_history() {
    let directory = tempfile::tempdir().unwrap();
    let session_path = directory.path().join("session.json");
    let fixture = Fixture::start_in(directory, |_| {});
    fixture.expect_commands(&["activate tab-1", "load tab-1 https://home.test/"]);
    fixture.arrive_titled(1, &["https://a.test/", "https://b.test/"], 1, "B");
    let changed = |state: &str| EngineEvent::HistoryChanged {
        tab: TabId(1),
        urls: vec![url("https://a.test/"), url("https://b.test/")],
        current: 1,
        title: None,
        state: Some(state.to_owned()),
    };
    fixture.engine(changed("STATE"));
    fixture.send(Input::TrimMemory(MemoryPressure::Critical));
    fixture.send(Input::OpenInTab { text: "c.test".into(), private: false, background: false });
    fixture.expect_commands(&["activate tab-2", "load tab-2 https://c.test/"]);
    fixture.send(Input::TrimMemory(MemoryPressure::Critical));
    fixture.expect_commands(&["close tab-1"]);
    fixture.send(Input::Switch { forward: false });
    fixture.expect_commands(&["activate tab-1", "load tab-1 https://b.test/ from STATE"]);
    fixture.wait_for_tab(|tab| tab.id == 1 && tab.can_go_back);
    // While the page is there, the engine knows better.
    fixture.send(Input::Open("https://b.test/".into()));
    fixture.expect_commands(&["activate tab-1", "load tab-1 https://b.test/"]);
    fixture.engine(changed("LATER"));
    fixture.page(1, PageEvent::Crashed);
    fixture.expect_commands(&["load tab-1 https://b.test/ from LATER"]);
    fixture.send(Input::SetVisible(false));
    fixture.expect_commands(&["SetVisible"]);
    fixture.send(Input::Home);
    fixture.expect_commands(&["activate tab-1"]);
    let saved = SessionSnapshot::load(&session_path).unwrap().unwrap();
    assert_eq!(saved.tabs[0].engine_state.as_deref(), Some("LATER"));
}

#[test]
fn the_lock_survives_a_link_that_leads_nowhere() {
    let fixture = Fixture::start();
    fixture.expect_commands(&["activate tab-1", "load tab-1 https://home.test/"]);
    fixture.arrive(1, "https://a.test/");
    let secure = crate::types::Security::Secure;
    fixture.wait_for_tab(|tab| tab.security == secure && !tab.loading);
    // The engine begins, gets no page, and does not repeat what it said about the old one.
    fixture.page(1, PageEvent::Started { url: "https://b.test/".into() });
    fixture.wait_for_tab(|tab| tab.security != secure && tab.loading);
    fixture.page(1, PageEvent::Ended { success: false });
    fixture.wait_for_tab(|tab| {
        tab.security == secure && !tab.loading && tab.url.as_deref() == Some("https://a.test/")
    });
}

#[test]
fn groups_hold_their_tabs_together() {
    let fixture = Fixture::at_home();
    fixture.open(1, "https://a.test/");
    for (tab, address) in [(2, "https://b.test/"), (3, "https://c.test/")] {
        fixture.send(Input::OpenInTab { text: address.into(), private: false, background: true });
        fixture.expect_commands(&[&format!("load tab-{tab} {address}")]);
    }
    let tabs = vec![TabId(1), TabId(3)];
    fixture.send(Input::CreateGroup { tabs, name: "Trip".into(), color: None });
    let state = fixture.wait_for_state(|state| !state.groups.is_empty());
    let group = state.groups[0].id;
    let grouped: Vec<_> = state.tabs.iter().map(|tab| (tab.id, tab.group)).collect();
    assert_eq!(grouped, [(1, Some(group)), (3, Some(group)), (2, None)]);

    // A link stays with the page that it is on.
    fixture.send(Input::OpenLink { url: "https://a.test/next".into(), background: true });
    fixture.expect_commands(&["load tab-4 https://a.test/next"]);
    let state = fixture.wait_for_state(|state| state.tabs.len() == 4);
    assert_eq!((state.tabs[1].id, state.tabs[1].group), (4, Some(group)));
    let group = GroupId(group);
    fixture.send(Input::NewTabInGroup(group));
    fixture.expect_commands(&["activate tab-5"]);
    fixture.wait_for_state(|state| state.tabs[3].id == 5 && state.tabs[3].group.is_some());

    fixture.send(Input::ChangeGroup { group, name: "Rome".into(), color: 4 });
    fixture.wait_for_state(|state| state.groups[0].name == "Rome" && state.groups[0].color == 4);
    fixture.send(Input::CloseGroup(group));
    let state = fixture.wait_for_state(|state| state.tabs.len() == 1);
    assert!(state.groups.is_empty() && state.can_undo_close);
    fixture.send(Input::UndoClose);
    fixture.wait_for_state(|state| state.tabs.len() == 4 && state.groups[0].name == "Rome");
    fixture.send(Input::DissolveGroup(group));
    fixture.wait_for_state(|state| state.tabs.len() == 4 && state.groups.is_empty());
}

#[test]
fn any_closed_tab_can_be_opened_again() {
    let fixture = Fixture::at_home();
    fixture.open(1, "https://a.test/");
    fixture.send(Input::OpenInTab {
        text: "https://b.test/".into(),
        private: false,
        background: true,
    });
    fixture.expect_commands(&["load tab-2 https://b.test/"]);
    fixture.send(Input::CloseNormalTabs);
    fixture.expect_commands(&["close tab-1", "close tab-2", "activate tab-3"]);
    let closed = || {
        let (reply, answer) = mpsc::channel();
        fixture.send(Input::ClosedTabs(reply));
        answer.recv_timeout(TIMEOUT).unwrap()
    };
    let urls: Vec<_> = closed().into_iter().map(|tab| tab.url).collect();
    assert_eq!(urls, ["https://b.test/", "https://a.test/"]);
    fixture.send(Input::Reopen(TabId(1)));
    fixture.expect_commands(&["activate tab-4", "load tab-4 https://a.test/"]);
    assert_eq!(closed().len(), 1);
    fixture.send(Input::ForgetClosedTabs);
    assert!(closed().is_empty());
}

#[test]
fn downloads_can_ask_where_to_go() {
    let directory = tempfile::tempdir().unwrap();
    let fixture = Fixture::start_in(directory, |config| {
        config.homepage = HOME.into();
        config.ask_where_to_save = true;
    });
    fixture.expect_commands(&["activate tab-1"]);
    fixture.open(1, "https://a.test/");
    let file = |body: u64| EngineEvent::DownloadRequested {
        tab: TabId(1),
        url: url("https://a.test/file"),
        file_name: "report.pdf".into(),
        mime: None,
        total: Some(15),
        tag: None,
        body: Some(body),
    };
    fixture.engine(file(7));
    let prompt = fixture.prompts.recv_timeout(TIMEOUT).unwrap();
    let suggested = PromptKind::SaveFile { file_name: "report.pdf".into(), total: Some(15) };
    assert_eq!((prompt.host.as_deref(), prompt.kind), (Some("a.test"), suggested));
    let folder = Some("content://tree/work".to_owned());
    let answer = PromptAnswer::Save { file_name: "../mine.pdf".into(), folder: folder.clone() };
    fixture.send(Input::AnswerPrompt(prompt.id, answer));
    fixture.expect_commands(&["save 7"]);
    let saved = loop {
        // The first news is that there are none yet.
        if let Some(saved) = fixture.downloads.recv_timeout(TIMEOUT).unwrap().pop() {
            break saved;
        }
    };
    assert!(saved.file_name.ends_with("mine.pdf") && !saved.file_name.contains('/'));
    assert!(saved.folder == folder && saved.created_at_millis > 0);
    fixture.send(Input::RenameDownload(DownloadId(saved.id as i64), "yours.pdf".into()));
    while fixture.downloads.recv_timeout(TIMEOUT).unwrap()[0].file_name != "yours.pdf" {}

    // Whoever does not answer gets nothing.
    fixture.engine(file(8));
    let prompt = fixture.prompts.recv_timeout(TIMEOUT).unwrap();
    fixture.send(Input::AnswerPrompt(prompt.id, PromptAnswer::Dismiss));
    fixture.expect_commands(&["DropBody"]);
    assert_eq!(fixture.services.storage.downloads().unwrap().len(), 1);
}

#[test]
fn sites_without_encryption_open_if_the_user_does_not_mind() {
    let start = |https_strict| {
        let directory = tempfile::tempdir().unwrap();
        let fixture = Fixture::start_in(directory, |config| {
            config.homepage = HOME.into();
            config.https_strict = https_strict;
        });
        fixture.expect_commands(&["activate tab-1"]);
        fixture.send(Input::Open("old.test".into()));
        fixture.expect_commands(&["activate tab-1", "load tab-1 https://old.test/"]);
        fixture
    };
    let fixture = start(false);
    fixture.fail(1, "https://old.test/", LoadError::ConnectionRefused);
    fixture.expect_commands(&["load tab-1 http://old.test/"]);

    // Somebody could be in between.
    let fixture = start(false);
    fixture.fail(1, "https://old.test/", LoadError::BadCertificate);
    fixture.wait_for_tab(|tab| tab.error.is_some() && tab.can_go_insecure);
    // It was the site's own wish to be encrypted.
    let fixture = start(false);
    fixture.send(Input::Open("https://safe.test/".into()));
    fixture.expect_commands(&["activate tab-1", "load tab-1 https://safe.test/"]);
    fixture.fail(1, "https://safe.test/", LoadError::ConnectionRefused);
    fixture.wait_for_tab(|tab| tab.error.is_some() && tab.host == "safe.test");

    let fixture = start(true);
    fixture.fail(1, "https://old.test/", LoadError::ConnectionRefused);
    fixture.wait_for_tab(|tab| tab.error.is_some() && tab.can_go_insecure);
}

#[test]
fn closed_sites_are_forgotten_when_the_app_is_left() {
    let directory = tempfile::tempdir().unwrap();
    let fixture = Fixture::start_in(directory, |config| {
        config.homepage = HOME.into();
        config.forget_sites = true;
    });
    fixture.expect_commands(&["clear true false", "activate tab-1"]);
    fixture.open(1, "https://www.a.test/");
    fixture.open(1, "https://login.a.test/");
    fixture.send(Input::OpenInTab {
        text: "https://b.test/".into(),
        private: false,
        background: true,
    });
    fixture.expect_commands(&["load tab-2 https://b.test/"]);
    fixture.send(Input::Close(TabId(1)));
    fixture.expect_commands(&["close tab-1", "activate tab-2"]);
    fixture.send(Input::SetVisible(false));
    let mut commands: Vec<_> =
        (0..3).map(|_| fixture.commands.recv_timeout(TIMEOUT).unwrap()).collect();
    commands.sort();
    let expected = ["SetVisible", "clear site login.a.test", "clear site www.a.test"];
    assert_eq!(commands, expected, "and not b.test, which is still open");
}

#[test]
fn nobody_is_asked_for_what_is_never_allowed() {
    let directory = tempfile::tempdir().unwrap();
    let fixture = Fixture::start_in(directory, |config| {
        config.homepage = HOME.into();
        config.block_camera = true;
        config.open_external_apps = false;
    });
    fixture.expect_commands(&["activate tab-1"]);
    fixture.open(1, "https://a.test/");
    let ask = |id, permission| EngineEvent::Prompt {
        tab: TabId(1),
        id,
        prompt: browser_engine::Prompt::Permission(permission),
    };
    fixture.engine(ask(1, browser_engine::Permission::CameraAndMicrophone));
    fixture.expect_commands(&["answer 1 Allow(false)"]);
    fixture.services.storage.set_permission("a.test", "camera", true).unwrap();
    fixture.engine(ask(2, browser_engine::Permission::Camera));
    fixture.expect_commands(&["answer 2 Allow(true)"]);
    fixture.engine(ask(3, browser_engine::Permission::Microphone));
    let prompt = fixture.prompts.recv_timeout(TIMEOUT).unwrap();
    assert_eq!(prompt.kind, PromptKind::Permission { permission: Permission::Microphone });

    fixture.engine(EngineEvent::ForeignLink {
        tab: TabId(1),
        url: url("tel:123"),
        is_wanted: true,
    });
    assert_eq!(fixture.note(), NO_OTHER_APPS);
}

#[test]
fn leaving_for_good_keeps_only_what_the_user_wants() {
    for close_tabs_on_exit in [false, true] {
        let directory = tempfile::tempdir().unwrap();
        let fixture = Fixture::start_in(directory, |config| {
            config.homepage = HOME.into();
            config.close_tabs_on_exit = close_tabs_on_exit;
        });
        fixture.expect_commands(&["activate tab-1"]);
        fixture.open(1, "https://a.test/");
        let (reply, answer) = mpsc::channel();
        fixture.send(Input::Exit(reply));
        answer.recv_timeout(TIMEOUT).unwrap();
        let saved = SessionSnapshot::load(&fixture.directory.path().join("session.json"));
        let expected = usize::from(!close_tabs_on_exit);
        assert_eq!(saved.unwrap().unwrap().tabs.len(), expected);
    }
}

#[test]
fn private_tabs_search_elsewhere_if_the_user_wants_that() {
    let fixture = Fixture::at_home();
    let search = |tab: u64, private: bool| {
        fixture.send(Input::OpenInTab { text: "two words".into(), private, background: true });
        let line = fixture.commands.recv_timeout(TIMEOUT).unwrap();
        assert!(line.starts_with(&format!("load tab-{tab} ")), "{line}");
        line
    };
    let usual = search(2, true);
    let change = |config: &BrowserConfig| {
        let mut config = config.clone();
        config.private_search_engine = config.known_search_engine("Startpage");
        assert!(config.private_search_engine.is_some());
        Ok(config)
    };
    fixture.services.change_config(change).unwrap();
    fixture.send(Input::ConfigChanged);
    assert!(search(3, true).contains("startpage.com"));
    assert_eq!(search(4, false).replace("tab-4", "tab-2") + " private", usual);
}

#[test]
fn the_shields_of_a_site_can_be_reset() {
    let fixture = Fixture::at_home();
    fixture.open(1, "https://a.test/");
    fixture.send(Input::SetShield(false));
    fixture.wait_for_tab(|tab| !tab.shield_enabled);
    fixture.send(Input::ResetShields);
    fixture.wait_for_tab(|tab| tab.shield_enabled);
    assert!(fixture.services.storage.changed_sites().unwrap().is_empty());
}

#[test]
fn scripts_can_be_blocked_everywhere_but_on_some_sites() {
    let fixture = Fixture::at_home();
    let change =
        |config: &BrowserConfig| Ok(BrowserConfig { block_scripts: true, ..config.clone() });
    fixture.services.change_config(change).unwrap();
    fixture.send(Input::ConfigChanged);
    fixture.expect_commands(&["configure Off Some(true) false"]);
    fixture.open(1, "https://a.test/");
    let choices = fixture.services.shield_choices(&url("https://a.test/"), false);
    assert!(choices.block_scripts);
    fixture.send(Input::SetShields(ShieldChoices { block_scripts: false, ..choices }));
    fixture.wait_for_tab(|tab| !tab.shields.block_scripts);
    let rules = fixture.services.page_rules(&fixture.services.config());
    assert!(rules.all_scriptless);
    assert_eq!((rules.scripted, rules.scriptless), (vec!["a.test".to_owned()], vec![]));
}
