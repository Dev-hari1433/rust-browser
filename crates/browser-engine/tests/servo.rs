//! Drives the real Servo engine, headless, against a local web server.
//!
//! Servo can be started once per process, so this is one test with stages.

use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpListener};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use browser_core::{BrowserConfig, DohMode, Security, TabId, TabIdAllocator, Url};
use browser_engine::{
    AccessibilityAction, AccessibleNode, AccessibleRole, ConsoleLevel, EditKey, EngineCommand,
    EngineError, EngineEvent, EngineHandle, EngineOptions, LoadPhase, PageOptions, Permission,
    Position, Prompt, PromptAnswer, PromptId, RgbaImage, SurfaceTarget, TouchPhase,
};
use browser_ext::{Extensions, UserScript, UserStyle};
use browser_net::{ContentBlocker, DohConfig, PolicyEngine, ProxyServer, Resolver, tls_config};

const TIMEOUT: Duration = Duration::from_secs(60);
/// How long to wait for something that must not happen; the server takes half as long.
const LATE: Duration = Duration::from_secs(2);
const WIDTH: u32 = 400;
const HEIGHT: u32 = 600;

fn page(path: &str) -> Option<&'static str> {
    Some(match path {
        "/red" => {
            "<!doctype html><title>Red</title><style>html{background:#f00}</style>\
             <a href=/blue style='position:absolute;left:0;top:0;width:100px;height:100px'>go</a>\
             <div style='height:20000px'></div>"
        }
        "/blue" => {
            "<!doctype html><title>Blue</title><style>html{background:#00f}</style>\
             <img src=http://ads.blocked.test/pixel.png>"
        }
        "/form" => {
            "<!doctype html><title>Form</title>\
             <input id=field style='position:absolute;left:0;top:0;width:200px;height:80px'>\
             <button style='position:absolute;left:0;top:200px;width:200px;height:80px' \
             onclick=\"window.open('/blue')\">pop up</button>"
        }
        "/controls" => {
            "<!doctype html><title>Controls</title><style>\
             body{margin:0}body>*{position:absolute;left:0;width:200px;height:60px}</style>\
             <select id=choice style='top:0'><option>One<optgroup label=More><option>Two\
             <option disabled>Three</optgroup></select>\
             <input id=file type=file accept='.txt' style='top:100px'>\
             <a href='/blue#link' style='top:200px'>A link</a>\
             <a href='tel:+123' style='top:300px'>Call</a>\
             <a href='/file' style='top:400px'>File</a>"
        }
        "/article" => {
            "<!doctype html><title>Article</title><style>.sponsored-box,#x{height:50px}</style>\
             <h1>Needles</h1><p>A <b>nee</b>dle in the hay, a second needle.</p>\
             <p style='display:none'>hidden needle</p><div class=sponsored-box>Buy!</div>\
             <div class=built-in-ad>Ad</div><div style='height:5000px'></div>\
             <p id=last>The last Needle</p>"
        }
        "/extras" => {
            "<!doctype html><title>Extras</title><style>p{color:#000;background:#fff}</style>\
             <p id=text>Text</p><img id=picture style='background:#0f0'>\
             <script>console.warn('from', 'page'); window.early = window.byScript</script>"
        }
        "/colors" => include_str!("colors.html"),
        "/late" => "<!doctype html><title>Late</title>",
        "/agent" => "<!doctype html><title>Agent</title><p>Agent",
        _ => return None,
    })
}

fn special(path: &str, head: &str) -> Option<String> {
    let (headers, body) = match path {
        "/file" => (
            "Content-Disposition: attachment; filename=\"report.pdf\"\r\n\
              Content-Type: application/pdf\r\n",
            "%PDF",
        ),
        "/login" => (
            "Content-Type: text/html\r\nSet-Cookie: id=7; Max-Age=600\r\n",
            "<!doctype html><title>Login</title>",
        ),
        "/secret"
            if !head.contains("Authorization: Basic dTpw")
                && !head.contains("authorization: Basic dTpw") =>
        {
            let answer = "HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: Basic realm=\"x\"\r\n\
                 Content-Length: 0\r\nConnection: close\r\n\r\n";
            return Some(answer.to_owned());
        }
        "/secret" => ("Content-Type: text/html\r\n", "<!doctype html><title>Secret</title>"),
        _ => return None,
    };
    let length = body.len();
    Some(format!(
        "HTTP/1.1 200 OK\r\n{headers}Content-Length: {length}\r\nConnection: close\r\n\r\n{body}"
    ))
}

/// Serves `page` and records the path of every request.
fn serve() -> (SocketAddr, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let requests = Arc::new(Mutex::new(Vec::new()));
    let log = requests.clone();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let (mut stream, log) = (stream.unwrap(), log.clone());
            thread::spawn(move || {
                let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
                let Some(Ok(request)) = lines.next() else { return };
                let head: Vec<_> =
                    lines.map_while(Result::ok).take_while(|line| !line.is_empty()).collect();
                let head = head.join("\n");
                let path = request.split(' ').nth(1).unwrap_or("/").to_owned();
                if let Some(answer) = special(&path, &head) {
                    log.lock().unwrap().push(path);
                    let _ = stream.write_all(answer.as_bytes());
                    return;
                }
                if path.starts_with("/agent") {
                    log.lock().unwrap().push(head);
                }
                if path.starts_with("/hang") {
                    log.lock().unwrap().push(path);
                    thread::sleep(Duration::from_secs(600));
                    return;
                }
                if path == "/late" {
                    log.lock().unwrap().push(path.clone());
                    thread::sleep(LATE / 2);
                }
                let (status, body) = match page(path.split('?').next().unwrap_or_default()) {
                    Some(body) => ("200 OK", body),
                    None => ("404 Not Found", "missing"),
                };
                log.lock().unwrap().push(path);
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status}\r\nContent-Type: text/html\r\nCache-Control: no-store\r\n\
                     Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            });
        }
    });
    (address, requests)
}

fn rules() -> adblock::Engine {
    let rules = "127.0.0.1##.built-in-ad\n##.sponsored-box";
    adblock::Engine::new_with_list_text(rules)
}

struct Browser {
    engine: EngineHandle,
    events: Receiver<EngineEvent>,
}

impl Browser {
    fn send(&self, command: EngineCommand) {
        self.engine.send(command).unwrap();
    }

    /// Skips events until one matches.
    fn wait_for(&self, what: &str, matches: impl Fn(&EngineEvent) -> bool) -> EngineEvent {
        let deadline = Instant::now() + TIMEOUT;
        let mut seen = Vec::new();
        while let Ok(event) =
            self.events.recv_timeout(deadline.saturating_duration_since(Instant::now()))
        {
            if matches(&event) {
                return event;
            }
            seen.push(event);
        }
        panic!("timed out waiting for {what}; saw {seen:#?}");
    }

    fn wait_loaded(&self, tab: TabId) {
        self.wait_for("the page to load", |event| {
            *event == EngineEvent::Load { tab, phase: LoadPhase::Finished }
        });
    }

    fn evaluate(&self, script: &str) -> Result<String, EngineError> {
        let (sender, receiver) = mpsc::channel();
        self.send(EngineCommand::Evaluate {
            script: script.to_owned(),
            reply: Box::new(move |result| sender.send(result).unwrap()),
        });
        receiver.recv_timeout(TIMEOUT).expect("no reply to a script")
    }

    fn number(&self, script: &str) -> f64 {
        self.evaluate(script).unwrap().parse().unwrap()
    }

    fn capture(&self) -> RgbaImage {
        let (sender, receiver) = mpsc::channel();
        self.send(EngineCommand::Capture {
            reply: Box::new(move |result| sender.send(result).unwrap()),
        });
        receiver.recv_timeout(TIMEOUT).expect("no reply to a capture").unwrap()
    }

    /// The frame may arrive a little after the load event.
    fn wait_for_color(&self, expected: [u8; 4]) -> RgbaImage {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            let image = self.capture();
            let (x, y) = (image.width() - 5, image.height() - 5);
            if image.get_pixel(x, y).0 == expected {
                return image;
            }
            assert!(Instant::now() < deadline, "still {:?}", image.get_pixel(x, y));
            thread::sleep(Duration::from_millis(50));
        }
    }

    fn touch(&self, phase: TouchPhase, x: f32, y: f32) {
        self.send(EngineCommand::Touch { pointer: 0, phase, x, y });
    }

    fn tap(&self, x: f32, y: f32) {
        self.touch(TouchPhase::Down, x, y);
        thread::sleep(Duration::from_millis(30));
        self.touch(TouchPhase::Up, x, y);
    }

    fn load(&self, tab: TabId, url: Url, options: PageOptions) {
        self.send(EngineCommand::Load { tab, url, options });
    }

    /// Loads a page whose title is known, and waits until it can be used.
    fn open(&self, tab: TabId, url: Url, title: &str) {
        self.load(tab, url, PageOptions::default());
        self.wait_ready(tab, title);
    }

    fn wait_ready(&self, tab: TabId, title: &str) {
        self.wait_for(title, |event| {
            matches!(event, EngineEvent::TitleChanged { tab: changed, title: Some(new) }
                if *changed == tab && new == title)
        });
        self.wait_loaded(tab);
        // Taps are ignored until the new page has been drawn.
        self.capture();
        thread::sleep(Duration::from_millis(300));
    }

    fn prompt(&self) -> (PromptId, Prompt) {
        match self.wait_for("a prompt", |event| matches!(event, EngineEvent::Prompt { .. })) {
            EngineEvent::Prompt { id, prompt, .. } => (id, prompt),
            _ => unreachable!(),
        }
    }

    fn answer(&self, id: PromptId, answer: PromptAnswer) {
        self.send(EngineCommand::AnswerPrompt { id, answer });
    }

    /// Runs a script without waiting for it, as a prompt may block it.
    fn start(&self, script: &str) {
        let script = format!("setTimeout(() => {{ {script} }}, 0)");
        self.send(EngineCommand::Evaluate { script, reply: Box::new(|_| {}) });
    }

    fn wait_until(&self, script: &str, expected: &str) {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            let found = self.evaluate(script);
            if found.as_deref().is_ok_and(|found| found == expected) {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "{script} is {found:?}, not {expected:?}; saw {:?}",
                self.events.try_iter().collect::<Vec<_>>()
            );
            thread::sleep(Duration::from_millis(20));
        }
    }

    /// Makes the engine send the whole tree again, and forgets the ones before.
    fn restart_accessibility(&self) {
        self.send(EngineCommand::SetAccessibility(false));
        self.evaluate("0").unwrap();
        self.events.try_iter().for_each(drop);
        self.send(EngineCommand::SetAccessibility(true));
    }

    fn find_result(&self) -> (u32, u32) {
        match self.wait_for("matches", |event| matches!(event, EngineEvent::FindResult { .. })) {
            EngineEvent::FindResult { current, total, .. } => (current, total),
            _ => unreachable!(),
        }
    }

    fn attach(&self, width: u32, height: u32) {
        let target = SurfaceTarget::Headless { width, height };
        self.send(EngineCommand::AttachSurface { target, density: 1.0 });
    }
}

const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];

fn main() {
    browses_with_servo();
    println!("browses_with_servo ... ok");
    // Servo leaves SpiderMonkey's helper threads waiting on global locks, so
    // the C++ destructors that a normal exit runs would crash. Android never
    // runs them either: it kills the process.
    unsafe { libc::_exit(0) }
}

fn browses_with_servo() {
    let (address, requests) = serve();
    let url = |path: &str| Url::parse(&format!("http://{address}{path}")).unwrap();
    let hits = |path: &str| requests.lock().unwrap().iter().filter(|hit| *hit == path).count();

    let config = BrowserConfig { blocked_hosts: vec!["blocked.test".into()], ..Default::default() };
    let profile = tempfile::tempdir().unwrap();
    let tab_ids = TabIdAllocator::default();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let resolver = Resolver::new(
        DohConfig::new(DohMode::Off, "https://dns.test/").unwrap(),
        tls_config([]).unwrap(),
    );
    let proxy = runtime.block_on(ProxyServer::start(resolver)).unwrap();
    let blocker = ContentBlocker::new();
    blocker.install(rules());
    let extensions = Extensions::default();
    let options = || EngineOptions {
        data_dir: profile.path().to_owned(),
        policy: Arc::new(PolicyEngine::from_config(&config)),
        blocker: blocker.clone(),
        extensions: extensions.clone(),
        proxy_uri: Some(proxy.uri()),
        global_privacy_control: true,
        tab_ids: tab_ids.clone(),
    };
    let (sink, events) = mpsc::channel();
    let sink = Mutex::new(sink);
    let engine = EngineHandle::start_servo(
        options(),
        Arc::new(move |event| drop(sink.lock().unwrap().send(event))),
    )
    .unwrap();
    assert!(matches!(
        EngineHandle::start_servo(options(), Arc::new(|_| {})),
        Err(EngineError::AlreadyStarted)
    ));
    let browser = Browser { engine, events };

    // Loads a page that never arrives, which must not keep others from loading.
    let hang = |tab: TabId, path: &str| {
        browser.load(tab, url(path), PageOptions::default());
        browser.attach(WIDTH, HEIGHT);
        let deadline = Instant::now() + TIMEOUT;
        while hits(path) == 0 {
            assert!(Instant::now() < deadline, "{path} was not requested");
            thread::sleep(Duration::from_millis(20));
        }
    };

    // A page requested before the surface exists loads once it does.
    let tab = tab_ids.next_id();
    browser.send(EngineCommand::ActivateTab(Some(tab)));
    hang(tab, "/hang/first");
    browser.send(EngineCommand::Load { tab, url: url("/red"), options: PageOptions::default() });
    browser.wait_for("the title", |event| {
        *event == EngineEvent::TitleChanged { tab, title: Some("Red".into()) }
    });
    browser.wait_loaded(tab);
    let image = browser.wait_for_color(RED);
    assert_eq!(image.dimensions(), (WIDTH, HEIGHT));

    // Stopping works before there is any page, and leaves nothing behind.
    let stopped = tab_ids.next_id();
    browser.send(EngineCommand::ActivateTab(Some(stopped)));
    let stop = |tab: TabId| {
        browser.send(EngineCommand::Stop(tab));
        browser.wait_for("the page to stop", |event| {
            *event == EngineEvent::Load { tab, phase: LoadPhase::Stopped }
        });
    };
    hang(stopped, "/hang/stopped");
    stop(stopped);
    browser.open(stopped, url("/red"), "Red");
    // The page before stays, even if the server answers in the end.
    browser.load(stopped, url("/late"), PageOptions::default());
    while hits("/late") == 0 {
        thread::sleep(Duration::from_millis(20));
    }
    stop(stopped);
    thread::sleep(LATE);
    assert_eq!(browser.evaluate("document.title").unwrap(), "Red");
    browser.open(stopped, url("/blue"), "Blue");
    browser.send(EngineCommand::CloseTab(stopped));
    browser.send(EngineCommand::ActivateTab(Some(tab)));
    browser.wait_for_color(RED);

    assert_eq!(browser.evaluate("navigator.globalPrivacyControl").unwrap(), "true");
    assert!(browser.evaluate("throw 1").is_err());

    // Dragging scrolls, and letting go at speed keeps scrolling: a fling.
    browser.touch(TouchPhase::Down, 200.0, 550.0);
    for step in 1..=10 {
        thread::sleep(Duration::from_millis(16));
        browser.touch(TouchPhase::Move, 200.0, 550.0 - 40.0 * step as f32);
    }
    browser.touch(TouchPhase::Up, 200.0, 150.0);
    let deadline = Instant::now() + TIMEOUT;
    while browser.number("scrollY") <= 450.0 {
        assert!(Instant::now() < deadline, "no fling: scrollY = {}", browser.number("scrollY"));
        thread::sleep(Duration::from_millis(20));
    }

    // Reloading reaches the server again.
    let before = hits("/red");
    browser.send(EngineCommand::Reload(tab));
    browser.wait_loaded(tab);
    assert_eq!(hits("/red"), before + 1);
    browser.evaluate("scrollTo(0, 0)").unwrap();
    browser.wait_for_color(RED);
    thread::sleep(Duration::from_millis(300));

    // Tapping a link navigates, and the ad on the new page is never requested.
    browser.tap(50.0, 50.0);
    let blocked = browser.wait_for("the ad to be blocked", |event| {
        matches!(event, EngineEvent::RequestBlocked { .. })
    });
    let EngineEvent::RequestBlocked { tab: blocked_tab, url: blocked_url, .. } = blocked else {
        unreachable!()
    };
    assert_eq!(blocked_tab, Some(tab));
    assert_eq!(blocked_url.host_str(), Some("ads.blocked.test"));
    browser.wait_for_color(BLUE);

    browser.send(EngineCommand::GoBack(tab));
    browser.wait_for("going back", |event| {
        matches!(event, EngineEvent::HistoryChanged { urls, current: 0, .. } if urls.len() == 2)
    });
    browser.wait_for_color(RED);
    browser.send(EngineCommand::GoForward(tab));
    browser.wait_for("going forward", |event| {
        matches!(event, EngineEvent::HistoryChanged { current: 1, .. })
    });
    browser.wait_for_color(BLUE);

    // Losing the surface does not lose the page, whatever size the next one has.
    browser.send(EngineCommand::DetachSurface);
    browser.send(EngineCommand::SetVisible(false));
    browser.send(EngineCommand::SetVisible(true));
    browser.attach(HEIGHT, WIDTH);
    assert_eq!(browser.wait_for_color(BLUE).dimensions(), (HEIGHT, WIDTH));
    let deadline = Instant::now() + TIMEOUT;
    while browser.number("innerWidth") != f64::from(HEIGHT) {
        assert!(Instant::now() < deadline, "the page was not laid out again");
        thread::sleep(Duration::from_millis(20));
    }
    browser.send(EngineCommand::ResizeSurface { width: WIDTH, height: HEIGHT });
    assert_eq!(browser.wait_for_color(BLUE).dimensions(), (WIDTH, HEIGHT));

    // Insecure public pages are upgraded even when a page links to them.
    browser.evaluate("location.href = 'http://insecure.test/x?y'").unwrap();
    browser.wait_for("the upgrade", |event| {
        matches!(event, EngineEvent::UrlChanged { url, .. }
            if url.as_str() == "https://insecure.test/x?y")
    });

    hang(tab, "/hang/later");

    // Typing into a field through the soft keyboard.
    browser.send(EngineCommand::Load { tab, url: url("/form"), options: PageOptions::default() });
    browser.wait_for("the form", |event| {
        *event == EngineEvent::TitleChanged { tab, title: Some("Form".into()) }
    });
    browser.wait_loaded(tab);
    browser.wait_for_color([255, 255, 255, 255]);
    thread::sleep(Duration::from_millis(300));
    browser.tap(50.0, 40.0);
    browser.wait_for("the keyboard", |event| {
        *event == EngineEvent::KeyboardRequested { tab, multiline: false }
    });
    browser.send(EngineCommand::InsertText("héllo!".into()));
    browser.send(EngineCommand::PressKey(EditKey::Backspace));
    let deadline = Instant::now() + TIMEOUT;
    while browser.evaluate("field.value").unwrap() != "héllo" {
        assert!(Instant::now() < deadline, "typed {:?}", browser.evaluate("field.value"));
        thread::sleep(Duration::from_millis(20));
    }

    // A pop-up becomes a tab of its own.
    browser.tap(100.0, 240.0);
    let opened =
        browser.wait_for("the pop-up", |event| matches!(event, EngineEvent::PopupOpened { .. }));
    let EngineEvent::PopupOpened { tab: popup, opener } = opened else { unreachable!() };
    assert_eq!(opener, tab);
    assert_ne!(popup, tab);
    browser.send(EngineCommand::ActivateTab(Some(popup)));
    browser.wait_for_color(BLUE);
    browser.send(EngineCommand::ActivateTab(Some(tab)));
    browser.send(EngineCommand::CloseTab(popup));
    browser.wait_for_color([255, 255, 255, 255]);

    prompts_reach_the_user(&browser, tab, &url);
    links_and_files_leave_the_browser(&browser, tab, &url);
    page_tools_work(&browser, tab, &url, &requests);
    glyphs_have_colors(&browser, tab, &url);
    the_user_can_add_to_pages(&browser, tab, &url, &extensions);
    addresses_and_copies(&browser, tab, tab_ids.next_id(), &url, &requests);
    private_tabs_are_kept_apart(&browser, tab, tab_ids.next_id(), &url);
    a_bad_certificate_needs_consent(&browser, tab);
    a_screen_reader_can_use_the_page(&browser, tab, &url);

    let frames = browser_engine::performance();
    assert!(frames.frames > 0 && frames.first_frame.is_some());

    let (sender, receiver) = mpsc::channel();
    let reply = Box::new(move |done| sender.send(done).unwrap());
    browser.send(EngineCommand::ClearBrowsingData { sites: true, cache: true, reply });
    receiver.recv_timeout(TIMEOUT).unwrap().unwrap();
    assert_eq!(browser.evaluate("1 + 1").unwrap(), "2");
    browser.engine.shut_down();
    let deadline = Instant::now() + TIMEOUT;
    while browser.engine.send(EngineCommand::DetachSurface).is_ok() {
        assert!(Instant::now() < deadline, "the engine did not shut down");
        thread::sleep(Duration::from_millis(10));
    }
}

fn prompts_reach_the_user(browser: &Browser, tab: TabId, url: &dyn Fn(&str) -> Url) {
    browser.open(tab, url("/controls"), "Controls");
    browser.start(
        "alert('Hi'); window.said = [confirm('Sure?'), confirm('No?'), prompt('Name', 'x')].join()",
    );
    let (id, prompt) = browser.prompt();
    assert_eq!(prompt, Prompt::Alert { message: "Hi".into() });
    browser.answer(id, PromptAnswer::Accept);
    let (id, prompt) = browser.prompt();
    assert_eq!(prompt, Prompt::Confirm { message: "Sure?".into() });
    browser.answer(id, PromptAnswer::Accept);
    let (id, _) = browser.prompt();
    browser.answer(id, PromptAnswer::Dismiss);
    let (id, prompt) = browser.prompt();
    assert_eq!(prompt, Prompt::Input { message: "Name".into(), default: "x".into() });
    browser.answer(id, PromptAnswer::Text("Ann".into()));
    // Answering twice changes nothing.
    browser.answer(id, PromptAnswer::Text("Bob".into()));
    browser.wait_until("window.said", "true,false,Ann");

    browser.tap(100.0, 30.0);
    let (id, prompt) = browser.prompt();
    let Prompt::Select { options, selected, multiple: false } = prompt else {
        panic!("{prompt:?}");
    };
    let labels: Vec<_> = options
        .iter()
        .map(|option| (option.label.as_str(), option.group.as_deref(), option.disabled))
        .collect();
    let expected =
        [("One", None, false), ("Two", Some("More"), false), ("Three", Some("More"), true)];
    assert_eq!(labels, expected);
    assert_eq!(selected, [options[0].id]);
    browser.answer(id, PromptAnswer::Options(vec![options[1].id]));
    browser.wait_until("choice.value", "Two");

    let upload = tempfile::Builder::new().suffix(".txt").tempfile().unwrap();
    std::fs::write(upload.path(), "content").unwrap();
    browser.tap(50.0, 130.0);
    let (id, prompt) = browser.prompt();
    assert_eq!(prompt, Prompt::File { extensions: vec!["txt".into()], multiple: false });
    browser.answer(id, PromptAnswer::Files(vec![upload.path().to_owned()]));
    browser.wait_until("file.files.length && file.files[0].size", "7");

    browser.send(EngineCommand::LongPress { x: 20.0, y: 210.0 });
    let (id, prompt) = browser.prompt();
    let Prompt::ContextMenu { link, .. } = prompt else { panic!("{prompt:?}") };
    assert_eq!(link, Some(url("/blue#link")));
    browser.answer(id, PromptAnswer::Dismiss);
    assert_eq!(browser.evaluate("document.title").unwrap(), "Controls");

    browser.start(
        "navigator.geolocation.getCurrentPosition(at => window.at = at.coords.latitude, \
         error => window.at = 'error ' + error.code)",
    );
    let (id, prompt) = browser.prompt();
    assert_eq!(prompt, Prompt::Permission(Permission::Geolocation));
    browser.answer(id, PromptAnswer::Allow(true));
    browser.wait_for("the wish for a position", |event| {
        matches!(event, EngineEvent::PositionWanted { .. })
    });
    let position = Position { latitude: 12.5, longitude: 77.5, accuracy: 10.0 };
    browser.send(EngineCommand::ProvidePosition(Ok(position)));
    browser.wait_for("the end of it", |event| *event == EngineEvent::PositionNotWanted);
    browser.wait_until("window.at", "12.5");

    browser.start("alert('forgotten')");
    let (id, _) = browser.prompt();
    browser.send(EngineCommand::ActivateTab(None));
    browser.wait_for("the withdrawal", |event| *event == EngineEvent::PromptDismissed { id });
    browser.send(EngineCommand::ActivateTab(Some(tab)));

    browser.load(tab, url("/secret"), PageOptions::default());
    let (id, prompt) = browser.prompt();
    assert_eq!(prompt, Prompt::SignIn { host: "127.0.0.1".into() });
    browser.answer(id, PromptAnswer::SignIn { user: "u".into(), password: "p".into() });
    browser.wait_ready(tab, "Secret");
}

fn links_and_files_leave_the_browser(browser: &Browser, tab: TabId, url: &dyn Fn(&str) -> Url) {
    browser.open(tab, url("/controls"), "Controls");
    browser.tap(20.0, 310.0);
    let event =
        browser.wait_for("the link", |event| matches!(event, EngineEvent::ExternalLink { .. }));
    let EngineEvent::ExternalLink { link, .. } = event else { unreachable!() };
    assert_eq!(link.url.as_str(), "tel:+123");

    browser.tap(20.0, 410.0);
    let event = browser
        .wait_for("the file", |event| matches!(event, EngineEvent::DownloadRequested { .. }));
    assert_eq!(
        event,
        EngineEvent::DownloadRequested {
            tab,
            url: url("/file"),
            file_name: "report.pdf".into(),
            mime: Some("application/pdf".into()),
        }
    );
    thread::sleep(Duration::from_millis(300));
    assert_eq!(browser.evaluate("document.title").unwrap(), "Controls");
}

fn page_tools_work(
    browser: &Browser,
    tab: TabId,
    url: &dyn Fn(&str) -> Url,
    requests: &Mutex<Vec<String>>,
) {
    browser.open(tab, url("/article"), "Article");
    browser.wait_until("getComputedStyle(document.querySelector('.built-in-ad')).display", "none");
    browser
        .wait_until("getComputedStyle(document.querySelector('.sponsored-box')).display", "none");

    browser.send(EngineCommand::Find("needle".into()));
    assert_eq!(browser.find_result(), (1, 4));
    // The frame with the marks may still be on its way.
    let marked = |image: &RgbaImage| {
        image.pixels().filter(|pixel| pixel[2] < 160 && pixel[0] > 200).count() > 500
    };
    let deadline = Instant::now() + TIMEOUT;
    while !marked(&browser.capture()) {
        assert!(Instant::now() < deadline, "the matches are not marked");
        thread::sleep(Duration::from_millis(50));
    }
    save(&browser.capture(), "find.png");
    browser.send(EngineCommand::FindNext { forward: false });
    assert_eq!(browser.find_result(), (4, 4));
    browser.wait_until("scrollY > 4000", "true");
    browser.touch(TouchPhase::Down, 200.0, 300.0);
    browser.wait_for("no pull to refresh", |event| *event == EngineEvent::PageAtTop(false));
    browser.touch(TouchPhase::Cancel, 200.0, 300.0);
    browser.send(EngineCommand::FindNext { forward: true });
    assert_eq!(browser.find_result(), (1, 4));
    browser.wait_until("scrollY", "0");
    browser.touch(TouchPhase::Down, 200.0, 300.0);
    browser.wait_for("pull to refresh", |event| *event == EngineEvent::PageAtTop(true));
    browser.touch(TouchPhase::Cancel, 200.0, 300.0);
    browser.send(EngineCommand::Find("no such text".into()));
    assert_eq!(browser.find_result(), (0, 0));
    browser.send(EngineCommand::Find(String::new()));
    assert_eq!(browser.find_result(), (0, 0));

    browser.send(EngineCommand::SetZoom { tab, zoom: 2.0 });
    browser.wait_until("innerWidth", "200");
    browser.send(EngineCommand::SetZoom { tab, zoom: 1.0 });
    browser.wait_until("innerWidth", "400");

    let (sender, receiver) = mpsc::channel();
    let reply = Box::new(move |jpeg| sender.send(jpeg).unwrap());
    browser.send(EngineCommand::Thumbnail { max_width: 200, reply });
    let jpeg = receiver.recv_timeout(TIMEOUT).unwrap().unwrap();
    assert!(jpeg.starts_with(&[0xff, 0xd8]) && jpeg.len() > 500);

    let (sender, receiver) = mpsc::channel();
    let reply = Box::new(move |html| sender.send(html).unwrap());
    browser.send(EngineCommand::ReadPage { reply });
    let html = receiver.recv_timeout(TIMEOUT).unwrap().unwrap();
    assert!(html.contains("The last Needle"));
    let html = "<!doctype html><title>Reader</title><p>Plain".to_owned();
    browser.send(EngineCommand::ShowReader { tab, html });
    browser.wait_ready(tab, "Reader");
    assert_eq!(browser.evaluate("location.pathname").unwrap(), "/article");
    browser.send(EngineCommand::Reload(tab));
    browser.wait_ready(tab, "Article");

    let desktop = PageOptions { desktop: true, ..Default::default() };
    browser.load(tab, url("/agent"), desktop);
    browser.wait_ready(tab, "Agent");
    browser.wait_until("innerWidth > 970 && innerWidth < 990", "true");
    let agent = browser.evaluate("navigator.userAgent").unwrap();
    assert!(agent.contains("X11; Linux x86_64"), "{agent}");
    let sent = requests.lock().unwrap().iter().rev().find(|head| head.contains("gent: ")).cloned();
    assert!(sent.as_ref().unwrap().contains(&agent), "{sent:?}");
    browser.send(EngineCommand::SetDesktopMode { tab, enabled: false });
    browser.wait_until("innerWidth", "400");

    // Scripts connect through the proxy as well, which refuses what is not on offer.
    browser.start(
        "const socket = new WebSocket('ws://127.0.0.1:1/'); \
         socket.onerror = () => window.socket = 'failed'",
    );
    browser.wait_until("window.socket", "failed");
}

fn the_user_can_add_to_pages(
    browser: &Browser,
    tab: TabId,
    url: &dyn Fn(&str) -> Url,
    extensions: &Extensions,
) {
    let script = |name: &str, header: &str, code: &str| {
        let source = format!(
            "// ==UserScript==\n// @name {name}\n// @match http://127.0.0.1/ext*\n{header}\n\
             // ==/UserScript==\n{code} // no line break at the end"
        );
        UserScript::parse(&source).unwrap()
    };
    let scripts = vec![
        script("Early", "// @run-at document-start", "unsafeWindow.byScript = 'early';"),
        script("Late", "// @grant GM_addStyle", "GM_addStyle('#text{margin-left:7px}');"),
        script("Broken", "", "throw new Error('oh no');"),
    ];
    let style = UserStyle {
        site: "127.0.0.1".parse().unwrap(),
        css: "#text{letter-spacing:3px !important}".into(),
    };
    extensions.replace(scripts, vec![style]);
    browser.send(EngineCommand::ReportConsole(true));
    browser.load(tab, url("/extras"), PageOptions::default());
    let mut messages = Vec::new();
    while messages.len() < 2 {
        let event =
            browser.wait_for("the console", |event| matches!(event, EngineEvent::Console { .. }));
        let EngineEvent::Console { level, message, .. } = event else { unreachable!() };
        messages.push((level, message));
    }
    assert_eq!(messages[0].0, ConsoleLevel::Warning);
    assert!(messages[0].1.contains("from") && messages[0].1.contains("page"), "{messages:?}");
    assert_eq!(messages[1].0, ConsoleLevel::Error);
    assert!(messages[1].1.contains("oh no"), "{messages:?}");
    browser.wait_until("document.title", "Extras");
    assert_eq!(browser.evaluate("window.early").unwrap(), "early");
    browser.wait_until("getComputedStyle(text).marginLeft", "7px");
    assert_eq!(browser.evaluate("getComputedStyle(text).letterSpacing").unwrap(), "3px");
    browser.send(EngineCommand::ReportConsole(false));

    // Another page is not affected, and nothing is left once all is switched off.
    browser.open(tab, url("/article"), "Article");
    assert_eq!(browser.evaluate("String(window.byScript)").unwrap(), "undefined");
    extensions.replace(Vec::new(), Vec::new());
    extensions.set_force_dark(true);
    browser.open(tab, url("/extras"), "Extras");
    assert_eq!(browser.evaluate("String(window.byScript)").unwrap(), "undefined");
    assert_eq!(browser.evaluate("getComputedStyle(text).letterSpacing").unwrap(), "normal");
    browser.wait_for_color([0x12, 0x12, 0x12, 255]);
    assert_eq!(browser.evaluate("getComputedStyle(text).color").unwrap(), "rgb(228, 228, 228)");
    let picture = browser.evaluate("getComputedStyle(picture).backgroundColor").unwrap();
    assert_eq!(picture, "rgb(0, 255, 0)");
    save(&browser.capture(), "dark.png");
    extensions.set_force_dark(false);
    browser.send(EngineCommand::Reload(tab));
    browser.wait_for_color([255, 255, 255, 255]);
}

fn addresses_and_copies(
    browser: &Browser,
    tab: TabId,
    other: TabId,
    url: &dyn Fn(&str) -> Url,
    requests: &Mutex<Vec<String>>,
) {
    let was_requested = |path: &str| requests.lock().unwrap().iter().any(|hit| hit == path);
    // Typed, and as a link on a page.
    browser.open(tab, url("/agent?a=1&utm_source=x"), "Agent");
    assert_eq!(browser.evaluate("location.search").unwrap(), "?a=1");
    browser.evaluate("location.href = '/agent?b=2&fbclid=y'").unwrap();
    browser.wait_until("location.search + document.title", "?b=2Agent");
    assert!(
        !requests
            .lock()
            .unwrap()
            .iter()
            .any(|hit| hit.contains("fbclid=y") && !hit.to_ascii_lowercase().contains("referer"))
    );

    // Several steps through the history at once.
    browser.open(tab, url("/article"), "Article");
    browser.open(tab, url("/blue"), "Blue");
    browser.send(EngineCommand::GoBy { tab, steps: -3 });
    browser.wait_until("location.search", "?a=1");
    browser.send(EngineCommand::GoBy { tab, steps: 2 });
    browser.wait_until("location.pathname", "/article");

    // In a page that exists, and in a new one.
    let html = "<!doctype html><title>Copy</title><p>Saved".to_owned();
    for tab in [tab, other] {
        browser.send(EngineCommand::ActivateTab(Some(tab)));
        browser.send(EngineCommand::ShowSaved {
            tab,
            url: url("/never"),
            options: PageOptions::default(),
            html: html.clone(),
        });
        browser.wait_ready(tab, "Copy");
        assert_eq!(browser.evaluate("location.pathname").unwrap(), "/never");
    }
    assert!(!was_requested("/never"));
    browser.send(EngineCommand::ActivateTab(Some(tab)));
    browser.send(EngineCommand::CloseTab(other));
}

fn private_tabs_are_kept_apart(
    browser: &Browser,
    tab: TabId,
    private: TabId,
    url: &dyn Fn(&str) -> Url,
) {
    let cookies = |private| {
        let (sender, receiver) = mpsc::channel();
        let reply = Box::new(move |cookies| sender.send(cookies).unwrap());
        browser.send(EngineCommand::Cookies { url: url("/login"), private, reply });
        receiver.recv_timeout(TIMEOUT).unwrap().unwrap()
    };
    browser.open(tab, url("/login"), "Login");
    browser.evaluate("localStorage.setItem('from', 'normal')").unwrap();
    assert_eq!(cookies(false).as_deref(), Some("id=7"));
    assert_eq!(cookies(true), None);

    let options = PageOptions { private: true, ..Default::default() };
    browser.send(EngineCommand::ActivateTab(Some(private)));
    browser.load(private, url("/agent"), options);
    browser.wait_ready(private, "Agent");
    assert_eq!(browser.evaluate("document.cookie").unwrap(), "");
    assert_eq!(browser.evaluate("String(localStorage.getItem('from'))").unwrap(), "null");
    browser.evaluate("localStorage.setItem('from', 'private')").unwrap();
    browser.evaluate("document.cookie = 'who=me; max-age=600'").unwrap();
    browser.wait_until("document.cookie", "who=me");
    assert_eq!(cookies(true).as_deref(), Some("who=me"));

    browser.send(EngineCommand::ActivateTab(Some(tab)));
    browser.send(EngineCommand::CloseTab(private));
    browser.send(EngineCommand::ClearPrivateData);
    assert_eq!(cookies(true), None);
    assert_eq!(browser.evaluate("localStorage.getItem('from')").unwrap(), "normal");

    browser.send(EngineCommand::ActivateTab(Some(private)));
    browser.load(private, url("/agent"), options);
    browser.wait_ready(private, "Agent");
    assert_eq!(browser.evaluate("String(localStorage.getItem('from'))").unwrap(), "null");
    browser.send(EngineCommand::ActivateTab(Some(tab)));
    browser.send(EngineCommand::CloseTab(private));
}

/// An HTTPS server whose certificate nobody vouches for.
fn serve_untrusted() -> SocketAddr {
    let issued = rcgen::generate_simple_self_signed(["localhost".to_owned()]).unwrap();
    let key = rustls::pki_types::PrivatePkcs8KeyDer::from(issued.signing_key.serialize_der());
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![issued.cert.der().clone()], key.into())
        .unwrap();
    let config = Arc::new(config);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let (stream, config) = (stream.unwrap(), config.clone());
            thread::spawn(move || {
                let connection = rustls::ServerConnection::new(config).unwrap();
                let mut stream = BufReader::new(rustls::StreamOwned::new(connection, stream));
                loop {
                    let mut line = String::new();
                    match stream.read_line(&mut line) {
                        Ok(0) | Err(_) => return,
                        Ok(_) if line == "\r\n" => break,
                        Ok(_) => {}
                    }
                }
                let body = "<!doctype html><title>Accepted</title>";
                let _ = write!(
                    stream.get_mut(),
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\n\
                     Connection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.get_mut().flush();
            });
        }
    });
    address
}

fn a_bad_certificate_needs_consent(browser: &Browser, tab: TabId) {
    let port = serve_untrusted().port();
    let url = Url::parse(&format!("https://localhost:{port}/")).unwrap();
    browser.load(tab, url, PageOptions::default());
    browser.wait_for("the certificate error", |event| {
        *event == EngineEvent::SecurityChanged { tab, security: Security::CertificateError }
    });
    browser.wait_until("document.title", "Connection not private");
    let reason = browser.evaluate("document.getElementById('reason').textContent").unwrap();
    assert!(reason.contains("authority"), "{reason}");
    save(&browser.capture(), "certificate.png");
    browser.evaluate("document.getElementById('allow').click()").unwrap();
    browser.wait_for("the exception", |event| {
        *event == EngineEvent::SecurityChanged { tab, security: Security::CertificateBypassed }
    });
    browser.wait_until("document.title", "Accepted");
}

fn a_screen_reader_can_use_the_page(browser: &Browser, tab: TabId, url: &dyn Fn(&str) -> Url) {
    browser.send(EngineCommand::SetAccessibility(true));
    browser.open(tab, url("/controls"), "Controls");
    browser.restart_accessibility();
    let has_link = |event: &EngineEvent| {
        matches!(event, EngineEvent::AccessibilityTree(nodes)
            if nodes.iter().any(|node| node.label == "A link"))
    };
    let EngineEvent::AccessibilityTree(nodes) = browser.wait_for("the tree", has_link) else {
        unreachable!()
    };
    let link = nodes.iter().find(|node| node.label == "A link").unwrap();
    assert_eq!((link.role, link.clickable), (AccessibleRole::Link, true));
    assert_eq!(link.bounds, [0, 200, 200, 260]);
    assert!(nodes.iter().any(|node| node.role == AccessibleRole::ComboBox), "{nodes:#?}");
    let action = AccessibilityAction::Click;
    browser.send(EngineCommand::AccessibilityAction { node: link.id, action });
    browser.wait_until("location.hash", "#link");
    browser.open(tab, url("/form"), "Form");
    let is_field = |node: &&AccessibleNode| node.role == AccessibleRole::TextField;
    let has_field = |event: &EngineEvent| matches!(event, EngineEvent::AccessibilityTree(nodes) if nodes.iter().any(|node| is_field(&node)));
    browser.restart_accessibility();
    let EngineEvent::AccessibilityTree(nodes) = browser.wait_for("the field", has_field) else {
        unreachable!()
    };
    let field = nodes.iter().find(is_field).unwrap().id;
    let action = AccessibilityAction::SetText("spoken".into());
    browser.send(EngineCommand::AccessibilityAction { node: field, action });
    browser.wait_until("field.value", "spoken");
    browser.send(EngineCommand::SetAccessibility(false));
}

fn glyphs_have_colors(browser: &Browser, tab: TabId, url: &dyn Fn(&str) -> Url) {
    const GREEN: [u8; 4] = [0, 255, 0, 255];
    const WHITE: [u8; 4] = [255, 255, 255, 255];
    browser.open(tab, url("/colors"), "Colors");
    let expected = [
        ("the composition", (50, 50), RED),
        ("the start of the linear gradient", (120, 50), GREEN),
        ("the end of the linear gradient", (180, 50), BLUE),
        ("the middle of the radial gradient", (50, 150), [255, 255, 0, 255]),
        ("the edge of the radial gradient", (90, 150), BLUE),
        ("the start of the sweep gradient", (150, 120), [0, 255, 255, 255]),
        ("the end of the sweep gradient", (150, 180), [255, 0, 255, 255]),
        ("the moved square", (150, 250), GREEN),
        ("next to the moved square", (50, 250), WHITE),
        ("below the moved square", (150, 350), WHITE),
    ];
    let deadline = Instant::now() + TIMEOUT;
    loop {
        let image = browser.capture();
        let wrong = expected.iter().find(|(_, (x, y), color)| image.get_pixel(*x, *y).0 != *color);
        let Some((what, (x, y), _)) = wrong else {
            save(&image, "colors.png");
            return;
        };
        if Instant::now() > deadline {
            save(&image, "colors.png");
            panic!("{what} is {:?}", image.get_pixel(*x, *y));
        }
        thread::sleep(Duration::from_millis(50));
    }
}

/// Keeps a picture for a person to look at, if they asked for it.
fn save(image: &RgbaImage, name: &str) {
    if let Some(directory) = std::env::var_os("SCREENSHOTS") {
        image.save(std::path::Path::new(&directory).join(name)).unwrap();
    }
}
