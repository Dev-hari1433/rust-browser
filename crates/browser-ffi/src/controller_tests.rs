use std::sync::Mutex;
use std::sync::mpsc::{self, Receiver, Sender};

use browser_core::Url;
use browser_engine::{EngineError, RenderBackend};

use super::*;
use crate::types::{DownloadState, LoadState, Permission, Prompt, PromptKind, Settings, Theme};

const TIMEOUT: Duration = Duration::from_secs(10);

/// Reports what the controller asks of the engine.
struct Recorder(Sender<String>);

impl RenderBackend for Recorder {
    fn execute(&mut self, command: EngineCommand) -> Result<(), EngineError> {
        let line = match command {
            EngineCommand::Load { tab, url, options } => {
                let mut line = format!("load {tab} {url}");
                if options.private {
                    line += " private";
                }
                if options.desktop {
                    line += " desktop";
                }
                if options.zoom != 1.0 {
                    line += &format!(" zoom {}", options.zoom);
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
            EngineCommand::ReadPage { reply } => {
                reply(Ok(ARTICLE.to_owned() + &"<p>Many words, in one article.".repeat(100)));
                return Ok(());
            }
            other => format!("{other:?}"),
        };
        let _ = self.0.send(line);
        Ok(())
    }

    fn pump(&mut self) {}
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
    fn on_keyboard_requested(&self, multiline: bool) {
        self.note(format!("keyboard {multiline}"));
    }
    fn on_keyboard_dismissed(&self) {
        self.note("no keyboard");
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
    fn on_page_at_top(&self, at_top: bool) {
        self.note(format!("top {at_top}"));
    }
    fn on_clipboard_write(&self, text: String) {
        self.note(format!("copied {text}"));
    }
    fn on_clipboard_read(&self, id: u64) {
        self.note(format!("paste {id}"));
    }
    fn on_location_wanted(&self, high_accuracy: bool) {
        self.note(format!("location {high_accuracy}"));
    }
    fn on_location_not_wanted(&self) {
        self.note("no location");
    }
    fn on_accessibility_tree(&self, nodes: Vec<crate::types::AccessibleNode>) {
        self.note(format!("{} nodes", nodes.len()));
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
        let services = Arc::new(Services::open(directory.path()).unwrap());

        let (commands_sender, commands) = mpsc::channel();
        let (notes_sender, notes) = mpsc::channel();
        let (states_sender, states) = mpsc::channel();
        let (prompts_sender, prompts) = mpsc::channel();
        let (downloads_sender, downloads) = mpsc::channel();
        let (inputs, receiver) = tokio::sync::mpsc::unbounded_channel();
        let controller = Controller::new(services.clone(), directory.path().to_owned());
        let tab_ids = controller.tab_ids();
        let engine =
            EngineHandle::start(Arc::new(|_| {}), move |_| Recorder(commands_sender)).unwrap();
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

    fn send(&self, input: Input) {
        self.inputs.send(input).unwrap();
    }

    fn engine(&self, event: EngineEvent) {
        self.send(Input::Engine(event));
    }

    /// What the engine reports when a page arrives.
    fn arrive(&self, tab: u64, address: &str) {
        let (tab, url) = (TabId(tab), url(address));
        self.engine(EngineEvent::Load { tab, phase: LoadPhase::Started });
        self.engine(EngineEvent::UrlChanged { tab, url: url.clone() });
        self.engine(EngineEvent::HistoryChanged { tab, urls: vec![url.clone()], current: 0 });
        self.engine(EngineEvent::TitleChanged { tab, title: Some("Title".into()) });
        self.engine(EngineEvent::SecurityChanged { tab, security: browser_core::Security::Secure });
        self.engine(EngineEvent::Load { tab, phase: LoadPhase::Finished });
        self.engine(EngineEvent::Visited { tab, url, title: Some("Title".into()) });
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

    let tab = TabId(1);
    let urls = vec![url("https://home.test/"), url("https://example.com/")];
    fixture.engine(EngineEvent::HistoryChanged { tab, urls, current: 1 });
    fixture.engine(EngineEvent::Load { tab, phase: LoadPhase::Finished });
    let info = fixture.wait_for_tab(|tab| tab.state == LoadState::Complete);
    assert_eq!(info.url.as_deref(), Some("https://example.com/"));
    assert!(info.can_go_back && !info.can_go_forward && info.progress == 100);
    fixture.send(Input::Back);
    fixture.expect_commands(&["GoBack"]);
}

#[test]
fn crashed_pages_are_loaded_afresh() {
    let fixture = Fixture::started();
    fixture.engine(EngineEvent::PageCrashed { tab: TabId(1), reason: "oom".into() });
    fixture.wait_for_tab(|tab| tab.state == LoadState::Crashed);
    fixture.send(Input::Reload);
    fixture.expect_commands(&["load tab-1 https://home.test/"]);
    fixture.send(Input::Reload);
    fixture.expect_commands(&["Reload"]);
}

#[test]
fn popups_open_and_close_as_tabs() {
    let fixture = Fixture::started();
    let (tab, opener) = (fixture.tab_ids.next_id(), TabId(1));
    fixture.engine(EngineEvent::PopupOpened { tab, opener });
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
    fixture.engine(EngineEvent::KeyboardRequested { tab: TabId(1), multiline: true });
    assert_eq!(fixture.note(), "keyboard true");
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
    fixture.expect_commands(&["Reload"]);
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
    fixture.expect_commands(&["Reload"]);
    fixture.wait_for_tab(|tab| !tab.shield_enabled);
    let prompt = browser_engine::Prompt::Permission(browser_engine::Permission::Camera);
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
    assert_eq!(storage.exempt_sites().unwrap(), [""; 0]);
    assert!(fixture.services.blocker.protects(&url("https://secret.test/")));
    // Everything in the profile, whatever the format.
    for entry in walk(fixture.directory.path()) {
        let bytes = std::fs::read(&entry).unwrap();
        let found = bytes.windows(6).any(|window| window == b"secret");
        assert!(!found, "{}", entry.display());
    }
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
    let link = || match classify(&url("tel:+4930123")) {
        Navigation::External(link) => link,
        _ => unreachable!(),
    };
    fixture.engine(EngineEvent::ExternalLink { tab: TabId(1), link: link() });
    // A page cannot pile up questions.
    fixture.engine(EngineEvent::ExternalLink { tab: TabId(1), link: link() });
    let prompt = fixture.prompts.recv_timeout(TIMEOUT).unwrap();
    let PromptKind::ExternalLink { target, .. } = &prompt.kind else { unreachable!() };
    assert_eq!(target, "+4930123");
    // Not the engine's business.
    fixture.send(Input::AnswerPrompt(prompt.id, PromptAnswer::Accept));
    fixture.engine(EngineEvent::ExternalLink { tab: TabId(1), link: link() });
    let second = fixture.prompts.recv_timeout(TIMEOUT).unwrap();
    assert_ne!(second.id, prompt.id);
    fixture.send(Input::NewTab { private: false });
    fixture.expect_commands(&["activate tab-2"]);
    assert_eq!(fixture.note(), format!("dismissed {}", second.id));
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

/// Servo's threads report the end of a load and the new address in either order.
#[test]
fn visits_count_even_if_the_address_comes_late() {
    let fixture = Fixture::started();
    let (tab, url) = (TabId(1), url("https://lighthouse.test/north"));
    fixture.engine(EngineEvent::Load { tab, phase: LoadPhase::Started });
    fixture.engine(EngineEvent::Load { tab, phase: LoadPhase::Finished });
    fixture.engine(EngineEvent::Visited { tab, url: url.clone(), title: Some("North".into()) });
    fixture.engine(EngineEvent::UrlChanged { tab, url: url.clone() });
    fixture.wait_for_tab(|tab| tab.url.as_deref() == Some(url.as_str()));
    let found = fixture.services.storage.suggestions("north", 5).unwrap();
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].title.as_deref(), Some("North"));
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
    fixture.arrive(1, "https://news.test/today");
    let tab = fixture.wait_for_tab(|tab| tab.reader_active && tab.state == LoadState::Complete);
    assert_eq!(tab.url.as_deref(), Some("https://news.test/today"));
    fixture.send(Input::ToggleReader);
    fixture.expect_commands(&["Reload"]);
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
    fixture.services.change_config(|config| settings.clone().apply_to(config)).unwrap();
    fixture.send(Input::ConfigChanged);
    assert_eq!(fixture.note(), "settings Amoled");
    assert!(!is_upgraded() && !fixture.services.blocker.protects(&page));
    fixture.send(Input::Home);
    fixture.expect_commands(&["activate tab-1", "load tab-1 https://new.test/"]);

    settings.homepage = "no address".into();
    assert!(fixture.services.change_config(|config| settings.apply_to(config)).is_err());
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
    fixture.engine(EngineEvent::DownloadRequested {
        tab: TabId(1),
        url: url(&format!("http://{address}/notes.txt")),
        file_name: "notes.txt".into(),
        mime: None,
    });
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
