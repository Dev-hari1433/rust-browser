//! Drives the real Servo engine, headless, against a local web server.
//!
//! Servo can be started once per process, so this is one test with stages.

use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpListener};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use browser_core::{BrowserConfig, TabId, TabIdAllocator, Url};
use browser_engine::{
    EditKey, EngineCommand, EngineError, EngineEvent, EngineHandle, EngineOptions, LoadPhase,
    RgbaImage, SurfaceTarget, TouchPhase,
};
use browser_net::PolicyEngine;

const TIMEOUT: Duration = Duration::from_secs(60);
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
        _ => return None,
    })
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
                while lines.next().is_some_and(|line| line.is_ok_and(|line| !line.is_empty())) {}
                let path = request.split(' ').nth(1).unwrap_or("/").to_owned();
                let (status, body) = match page(&path) {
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
    let options = || EngineOptions {
        data_dir: profile.path().to_owned(),
        policy: Arc::new(PolicyEngine::from_config(&config)),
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

    // A page requested before the surface exists loads once it does.
    let tab = tab_ids.next_id();
    browser.send(EngineCommand::ActivateTab(Some(tab)));
    browser.send(EngineCommand::Load { tab, url: url("/red") });
    browser.attach(WIDTH, HEIGHT);
    browser.wait_for("the title", |event| {
        *event == EngineEvent::TitleChanged { tab, title: Some("Red".into()) }
    });
    browser.wait_loaded(tab);
    let image = browser.wait_for_color(RED);
    assert_eq!(image.dimensions(), (WIDTH, HEIGHT));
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

    // Typing into a field through the soft keyboard.
    browser.send(EngineCommand::Load { tab, url: url("/form") });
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

    browser.send(EngineCommand::ClearBrowsingData);
    assert_eq!(browser.evaluate("1 + 1").unwrap(), "2");
    browser.engine.shut_down();
    let deadline = Instant::now() + TIMEOUT;
    while browser.engine.send(EngineCommand::DetachSurface).is_ok() {
        assert!(Instant::now() < deadline, "the engine did not shut down");
        thread::sleep(Duration::from_millis(10));
    }
}
