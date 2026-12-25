//! The whole native stack, from the API Kotlin uses down to Servo's pixels.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use std::{fs, thread};

use browser_engine::{EngineCommand, SurfaceTarget};
use browser_ffi::{
    AccessibleNode, Browser, BrowserListener, BrowserOptions, BrowserState, DownloadInfo,
    InternalPage, LoadState, Prompt, PromptAnswer, PromptKind, Settings, Shortcut, TabInfo,
    UserContent, UserContentKind,
};

const TIMEOUT: Duration = Duration::from_secs(60);

struct Listener {
    states: Mutex<Sender<BrowserState>>,
    prompts: Mutex<Sender<Prompt>>,
}

impl BrowserListener for Listener {
    fn on_state_changed(&self, state: BrowserState) {
        let _ = self.states.lock().unwrap().send(state);
    }
    fn on_downloads_changed(&self, _: Vec<DownloadInfo>) {}
    fn on_settings_changed(&self, _: Settings) {}
    fn on_keyboard_requested(&self, _: bool) {}
    fn on_keyboard_dismissed(&self) {}
    fn on_message(&self, message: String) {
        eprintln!("message: {message}");
    }
    fn on_engine_failed(&self, reason: String) {
        eprintln!("engine failed: {reason}");
    }
    fn on_prompt(&self, prompt: Prompt) {
        let _ = self.prompts.lock().unwrap().send(prompt);
    }
    fn on_prompt_dismissed(&self, _: u64) {}
    fn on_page_at_top(&self, _: bool) {}
    fn on_clipboard_write(&self, _: String) {}
    fn on_clipboard_read(&self, _: u64) {}
    fn on_location_wanted(&self, _: bool) {}
    fn on_location_not_wanted(&self) {}
    fn on_internal_page(&self, _: InternalPage) {}
    fn on_accessibility_tree(&self, _: Vec<AccessibleNode>) {}
}

fn wait_for_title(states: &Receiver<BrowserState>, title: &str) -> BrowserState {
    wait_for_tab(states, title, |_| true)
}

/// Servo reports the title and what is before and after a page in either order.
fn wait_for_tab(
    states: &Receiver<BrowserState>,
    title: &str,
    matches: impl Fn(&TabInfo) -> bool,
) -> BrowserState {
    let deadline = Instant::now() + TIMEOUT;
    loop {
        let state = states
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .unwrap_or_else(|_| panic!("never saw {title:?} finish loading"));
        if state.active_tab.as_ref().is_some_and(|tab| {
            tab.title.as_deref() == Some(title) && tab.state == LoadState::Complete && matches(tab)
        }) {
            return state;
        }
    }
}

fn wait_for_picture(
    browser: &Browser,
    matches: impl Fn(&browser_engine::RgbaImage) -> bool,
) -> browser_engine::RgbaImage {
    let deadline = Instant::now() + TIMEOUT;
    loop {
        let (reply, image) = mpsc::channel();
        let reply = Box::new(move |result| reply.send(result).unwrap());
        browser.engine().send(EngineCommand::Capture { reply }).unwrap();
        let image = image.recv_timeout(TIMEOUT).unwrap().unwrap();
        if matches(&image) {
            return image;
        }
        assert!(Instant::now() < deadline, "the page never looked as expected");
        thread::sleep(Duration::from_millis(50));
    }
}

fn main() {
    opens_pages_and_saves_the_session();
    println!("opens_pages_and_saves_the_session ... ok");
    // Servo leaves SpiderMonkey's helper threads waiting on global locks, so
    // the C++ destructors that a normal exit runs would crash. Android never
    // runs them either: it kills the process.
    unsafe { libc::_exit(0) }
}

fn opens_pages_and_saves_the_session() {
    // Every path is a page whose title is the path and whose colour is green.
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = server.local_addr().unwrap();
    thread::spawn(move || {
        for stream in server.incoming() {
            let mut stream = stream.unwrap();
            let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
            let Some(Ok(request)) = lines.next() else { continue };
            while lines.next().is_some_and(|line| line.is_ok_and(|line| !line.is_empty())) {}
            let path = request.split(' ').nth(1).unwrap_or("/");
            let script = if path == "/alert" { "<script>alert('Hello')</script>" } else { "" };
            let article = if path == "/article" {
                format!("<article><h1>Tides</h1>{}</article>", "<p>The sea rises and falls twice a day, because the moon pulls at it, and so does the sun, if less.".repeat(12))
            } else {
                String::new()
            };
            let body = format!(
                "<!doctype html><title>{path}</title><style>html{{background:#0f0}}</style>{script}{article}"
            );
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\n\
                 Connection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });

    let directory = tempfile::tempdir().unwrap();
    fs::write(
        directory.path().join("config.json"),
        format!(r#"{{"homepage": "http://{address}/home"}}"#),
    )
    .unwrap();
    let (sender, states) = mpsc::channel();
    let (prompt_sender, prompts) = mpsc::channel();
    let data_dir = directory.path().to_str().unwrap().to_owned();
    let options = BrowserOptions { data_dir, millis_since_launch: 100 };
    let listener = Listener { states: Mutex::new(sender), prompts: Mutex::new(prompt_sender) };
    let browser = Browser::new(options, Arc::new(listener)).unwrap();
    let target = SurfaceTarget::Headless { width: 320, height: 480 };
    browser.engine().send(EngineCommand::AttachSurface { target, density: 2.0 }).unwrap();

    wait_for_title(&states, "/home");
    browser.open(format!("{address}/next"));
    let state = wait_for_tab(&states, "/next", |tab| tab.can_go_back && !tab.can_go_forward);
    let tab = state.active_tab.unwrap();
    assert_eq!(tab.progress, 100);

    wait_for_picture(&browser, |image| image.get_pixel(5, 5).0 == [0, 255, 0, 255]);

    browser.go_back();
    wait_for_tab(&states, "/home", |tab| tab.can_go_forward);

    // What was visited is offered again.
    let found = browser.suggestions("nex".to_owned(), 5);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].title.as_deref(), Some("/next"));

    // Servo reports the end of a load and its address in either order.
    for number in 0..20 {
        browser.new_tab(false);
        browser.open(format!("{address}/visit{number}x"));
        wait_for_title(&states, &format!("/visit{number}x"));
        let deadline = Instant::now() + Duration::from_secs(10);
        while browser.suggestions(format!("visit{number}x"), 5).is_empty() {
            assert!(Instant::now() < deadline, "visit {number} was forgotten");
            thread::sleep(Duration::from_millis(5));
        }
        browser.close_tab();
        wait_for_title(&states, "/home");
    }

    browser.open(format!("{address}/alert"));
    let prompt = prompts.recv_timeout(TIMEOUT).unwrap();
    assert_eq!(prompt.kind, PromptKind::Alert { message: "Hello".into() });
    assert_eq!(prompt.host.as_deref(), Some("127.0.0.1"));
    browser.answer_prompt(prompt.id, PromptAnswer::Accept);
    wait_for_title(&states, "/alert");

    browser.open_in_tab(format!("{address}/private"), true, false);
    assert!(wait_for_title(&states, "/private").active_tab.unwrap().private);
    assert!(browser.suggestions("priv".to_owned(), 5).is_empty());
    browser.close_tab();
    wait_for_title(&states, "/alert");
    browser.open(format!("{address}/next"));
    wait_for_title(&states, "/next");

    // The reader replaces the green page with dark text on its own background.
    browser.open(format!("{address}/article"));
    wait_for_title(&states, "/article");
    browser.toggle_reader();
    let image = wait_for_picture(&browser, |image| {
        image.get_pixel(5, 5).0 == [250, 250, 250, 255]
            && image.pixels().filter(|pixel| pixel[0] < 90).count() > 1000
    });
    if let Some(directory) = std::env::var_os("SCREENSHOTS") {
        image.save(std::path::Path::new(&directory).join("reader.png")).unwrap();
    }
    browser.toggle_reader();
    wait_for_picture(&browser, |image| image.get_pixel(5, 5).0 == [0, 255, 0, 255]);

    extras_work_together(&browser, &states, &format!("http://{address}"));

    browser.open(format!("{address}/article"));
    wait_for_title(&states, "/article");
    let performance = browser.performance();
    assert!(performance.startup_millis.is_some_and(|millis| millis > 100), "{performance:?}");
    assert!(performance.frames > 0 && performance.resident_megabytes > 0, "{performance:?}");

    browser.set_visible(false);
    let session = directory.path().join("session.json");
    let deadline = Instant::now() + TIMEOUT;
    while !fs::read_to_string(&session).is_ok_and(|saved| saved.contains("/article")) {
        assert!(Instant::now() < deadline, "the session was not saved");
        thread::sleep(Duration::from_millis(20));
    }
}

/// What only the API and all layers together can show.
fn extras_work_together(browser: &Browser, states: &Receiver<BrowserState>, address: &str) {
    // Engines of the user's own are checked, used, and forgotten.
    let engines = browser.search_engines().len();
    assert!(browser.add_search_engine("Mine".into(), "https://no.example/".into()).is_err());
    browser.add_search_engine("Mine".into(), format!("{address}/find?q=%s")).unwrap();
    assert!(browser.add_search_engine("mine".into(), format!("{address}/%s")).is_err());
    assert_eq!(browser.search_engines().len(), engines + 1);
    browser.search_with("Mine".into(), "two words".into());
    let tab = wait_for_title(states, "/find?q=two+words").active_tab.unwrap();
    assert!(tab.can_go_back);
    browser.remove_search_engine("Mine".into()).unwrap();
    assert_eq!(browser.search_engines().len(), engines);
    // Off by default.
    assert!(browser.search_suggestions("whales".into(), false).is_empty());

    let id = browser.add_shortcut("example.com".into(), "Example".into()).unwrap();
    let url = "https://example.org/".to_owned();
    browser.update_shortcut(Shortcut { id, title: "Changed".into(), url: url.clone() }).unwrap();
    assert_eq!(browser.shortcuts()[0].url, url);
    browser.remove_shortcut(id).unwrap();
    assert!(browser.shortcuts().is_empty());

    let steps = browser.tab_history()[1].steps;
    assert_eq!(steps, -1);

    // A style of the user turns the green pages blue, at once.
    let style = |source: &str| UserContent {
        id: 0,
        kind: UserContentKind::Style,
        name: String::new(),
        site: "127.0.0.1".into(),
        source: source.into(),
        enabled: true,
    };
    assert!(browser.save_user_content(style(" ")).is_err());
    let id = browser.save_user_content(style("html { background: #00f !important }")).unwrap();
    wait_for_picture(browser, |image| image.get_pixel(5, 5).0 == [0, 0, 255, 255]);
    browser.enable_user_content(id, false).unwrap();
    wait_for_picture(browser, |image| image.get_pixel(5, 5).0 == [0, 255, 0, 255]);
    browser.delete_user_content(id).unwrap();
    assert!(browser.user_content().is_empty());

    // A saved page looks the same from the device.
    browser.open(format!("{address}/keep"));
    wait_for_title(states, "/keep");
    browser.save_page();
    let deadline = Instant::now() + TIMEOUT;
    while browser.saved_pages().is_empty() {
        assert!(Instant::now() < deadline, "the page was not saved");
        thread::sleep(Duration::from_millis(20));
    }
    let page = browser.saved_pages().remove(0);
    assert!(page.title == "/keep" && page.bytes > 0, "{page:?}");
    browser.open_saved_page(page.id);
    assert!(wait_for_title(states, "/keep").active_tab.unwrap().url.is_some());
    wait_for_picture(browser, |image| image.get_pixel(5, 5).0 == [0, 255, 0, 255]);
    browser.close_tab();
    browser.delete_saved_page(page.id).unwrap();
    assert!(browser.saved_pages().is_empty());

    // The diagnostics answer only while they are on.
    assert_eq!(browser.diagnostics_address(), None);
    let mut settings = browser.settings();
    (settings.developer_tools, settings.diagnostic_server) = (true, true);
    browser.update_settings(settings.clone()).unwrap();
    let diagnostics = browser.diagnostics_address().unwrap();
    browser.open(format!("{address}/logged"));
    wait_for_title(states, "/logged");
    assert!(browser.request_log(10).iter().any(|request| request.url.ends_with("/logged")));
    let (host, path) = diagnostics.trim_start_matches("http://").split_once('/').unwrap();
    let mut stream = std::net::TcpStream::connect(host).unwrap();
    write!(stream, "GET /{path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n").unwrap();
    let mut report = String::new();
    std::io::Read::read_to_string(&mut stream, &mut report).unwrap();
    assert!(report.contains("/logged") && report.contains("\"servo\":\"0.9.0\""), "{report}");
    (settings.developer_tools, settings.diagnostic_server) = (false, false);
    browser.update_settings(settings).unwrap();
    assert_eq!(browser.diagnostics_address(), None);
    assert!(browser.request_log(10).is_empty());
    assert!(!browser.frame_times().micros.is_empty());
}
