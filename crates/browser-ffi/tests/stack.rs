//! The whole native stack, from the API Kotlin uses down to Servo's pixels.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use std::{fs, thread};

use browser_engine::{EngineCommand, SurfaceTarget};
use browser_ffi::{Browser, BrowserListener, BrowserOptions, BrowserState, LoadState};

const TIMEOUT: Duration = Duration::from_secs(60);

struct Listener(Mutex<Sender<BrowserState>>);

impl BrowserListener for Listener {
    fn on_state_changed(&self, state: BrowserState) {
        let _ = self.0.lock().unwrap().send(state);
    }
    fn on_keyboard_requested(&self, _: bool) {}
    fn on_keyboard_dismissed(&self) {}
    fn on_message(&self, _: String) {}
    fn on_engine_failed(&self, reason: String) {
        eprintln!("engine failed: {reason}");
    }
}

fn wait_for_title(states: &Receiver<BrowserState>, title: &str) -> BrowserState {
    let deadline = Instant::now() + TIMEOUT;
    loop {
        let state = states
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .unwrap_or_else(|_| panic!("never saw {title:?} finish loading"));
        if state.active_tab.as_ref().is_some_and(|tab| {
            tab.title.as_deref() == Some(title) && tab.state == LoadState::Complete
        }) {
            return state;
        }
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
            let body = format!(
                "<!doctype html><title>{path}</title><style>html{{background:#0f0}}</style>"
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
    let data_dir = directory.path().to_str().unwrap().to_owned();
    let browser =
        Browser::new(BrowserOptions { data_dir }, Arc::new(Listener(Mutex::new(sender)))).unwrap();
    let target = SurfaceTarget::Headless { width: 320, height: 480 };
    browser.engine().send(EngineCommand::AttachSurface { target, density: 2.0 }).unwrap();

    wait_for_title(&states, "/home");
    browser.open(format!("{address}/next"));
    let tab = wait_for_title(&states, "/next").active_tab.unwrap();
    assert!(tab.can_go_back && !tab.can_go_forward);
    assert_eq!(tab.progress, 100);

    let deadline = Instant::now() + TIMEOUT;
    loop {
        let (reply, image) = mpsc::channel();
        let reply = Box::new(move |result| reply.send(result).unwrap());
        browser.engine().send(EngineCommand::Capture { reply }).unwrap();
        if image.recv_timeout(TIMEOUT).unwrap().unwrap().get_pixel(5, 5).0 == [0, 255, 0, 255] {
            break;
        }
        assert!(Instant::now() < deadline, "the page never appeared");
        thread::sleep(Duration::from_millis(50));
    }

    browser.go_back();
    let tab = wait_for_title(&states, "/home").active_tab.unwrap();
    assert!(tab.can_go_forward);

    browser.set_visible(false);
    let session = directory.path().join("session.json");
    while !fs::read_to_string(&session).is_ok_and(|saved| saved.contains("/next")) {
        assert!(Instant::now() < deadline, "the session was not saved");
        thread::sleep(Duration::from_millis(20));
    }
}
