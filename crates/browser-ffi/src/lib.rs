//! The boundary between Kotlin and Rust.
//!
//! * Everything on [`Browser`] except the crash reports only computes, so it is safe to
//!   call from the Android UI thread. The rest reads or writes files and belongs on a
//!   background thread.
//! * UniFFI catches panics in exported functions and throws them in Kotlin as
//!   `InternalException`, so none can unwind into the JVM. The browser stays usable
//!   afterwards.

uniffi::setup_scaffolding!();

mod logging;
mod types;

use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};

use browser_core::{
    BUILT_IN_ENGINES, CrashReports, PageLoad, SearchEngine, error_report, resolve_input, tombstone,
};

pub use types::*;

const CRASHES: &str = "crashes";
/// Typed by the user, this panics on purpose, to see that a panic does no harm.
const PANIC_TEST: &str = "about:crash-rust";

#[derive(Default)]
struct State {
    page: PageLoad,
    network: NetworkState,
}

#[derive(uniffi::Object)]
pub struct Browser {
    state: Mutex<State>,
    search: SearchEngine,
    reports: CrashReports,
}

#[uniffi::export]
impl Browser {
    /// `data_dir` is where the browser keeps its files.
    #[uniffi::constructor]
    pub fn new(data_dir: String) -> Self {
        let reports = crash_reports(Path::new(&data_dir));
        logging::init(reports.clone());
        Self { state: Mutex::default(), search: SearchEngine::default(), reports }
    }

    /// Decides what to do with text from the address bar: returns the address that the
    /// engine should load, which may be a search.
    pub fn open(&self, text: String, now: u64) -> Result<String, BrowserError> {
        let mut state = self.state();
        #[expect(clippy::panic, reason = "this is what the test is about")]
        if text.trim() == PANIC_TEST {
            panic!("the user asked for a panic");
        }
        let url = resolve_input(&text, &self.search)
            .map_err(|error| BrowserError::Refused(error.to_string()))?;
        state.page.request(url.as_str(), now);
        Ok(url.into())
    }

    /// Loads the same page again. Returns its address, or nothing on the start page.
    pub fn retry(&self, now: u64) -> Option<String> {
        self.state().page.retry(now)
    }

    /// The user pressed Stop. The engine has to be stopped as well.
    pub fn stop(&self) {
        self.state().page.stop();
    }

    pub fn back(&self) -> BackAction {
        self.state().page.back()
    }

    pub fn go_home(&self) {
        self.state().page.go_home();
    }

    /// Takes in what the engine reports. `now` is in milliseconds, from any start.
    pub fn handle(&self, event: EngineEvent, now: u64) -> PageView {
        self.state().page.handle(event, now)
    }

    pub fn view(&self, now: u64) -> PageView {
        self.state().page.view(now)
    }

    pub fn set_network(&self, network: NetworkState) {
        let mut state = self.state();
        state.page.set_online(network.connected);
        state.network = network;
    }

    /// The text for "Copy error report".
    pub fn error_report(&self, app: AppFacts, now: u64) -> String {
        let state = self.state();
        error_report(&state.page.view(now), state.page.facts(), &state.network, &app)
    }

    /// The latest first.
    pub fn crash_reports(&self) -> Vec<CrashReport> {
        self.reports.list()
    }

    pub fn clear_crash_reports(&self) -> Result<(), BrowserError> {
        self.reports.clear().map_err(|error| BrowserError::Storage(error.to_string()))
    }
}

impl Browser {
    /// Every change of the state is complete before anything can panic, so a state that
    /// a panic left locked is still good.
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The address of a search with a built-in engine, whatever the user's own engine is.
#[uniffi::export]
pub fn search_address(engine: String, query: String) -> Option<String> {
    let engine = BUILT_IN_ENGINES.iter().find(|known| known.name == engine)?;
    engine.engine().search_url(&query).ok().map(Into::into)
}

/// Writes a report about a crash that Rust did not notice itself. Works without a
/// [`Browser`], because that may be what crashed.
#[uniffi::export]
pub fn record_crash(data_dir: String, source: String, summary: String, details: String) {
    if let Err(error) = crash_reports(Path::new(&data_dir)).write(&source, &summary, &details) {
        tracing::error!(%error, "could not write a crash report");
    }
}

/// The readable part of Android's report about a crash in native code, or nothing if
/// it cannot be read.
#[uniffi::export]
pub fn describe_tombstone(bytes: Vec<u8>) -> Option<String> {
    tombstone::describe(&bytes)
}

fn crash_reports(data_dir: &Path) -> CrashReports {
    CrashReports::new(data_dir.join(CRASHES), env!("CARGO_PKG_VERSION"))
}

#[cfg(test)]
#[expect(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use std::panic::{AssertUnwindSafe, catch_unwind};

    use super::*;

    fn browser() -> (tempfile::TempDir, Browser) {
        let directory = tempfile::tempdir().unwrap();
        let browser = Browser::new(directory.path().to_string_lossy().into_owned());
        (directory, browser)
    }

    #[test]
    fn text_becomes_a_load() {
        let (_directory, browser) = browser();
        assert!(browser.view(0).home);
        assert_eq!(browser.open("weather".into(), 0).unwrap(), "https://duckduckgo.com/?q=weather");
        assert_eq!(browser.open("example.com".into(), 0).unwrap(), "https://example.com/");
        let view = browser.view(1);
        assert!(view.loading && !view.home);
        assert_eq!(view.host, "example.com");
        assert!(browser.open("javascript:alert(1)".into(), 2).is_err());
        assert_eq!(browser.view(3).host, "example.com", "a refused text changes nothing");
    }

    #[test]
    fn the_network_explains_errors() {
        let (_directory, browser) = browser();
        browser.set_network(NetworkState::default());
        browser.open("example.com".into(), 0).unwrap();
        let failed = EngineEvent::Failed {
            url: None,
            error: LoadError::UnknownHost,
            code: "ERROR_UNKNOWN_HOST".into(),
        };
        assert_eq!(browser.handle(failed, 5).error, Some(LoadError::Offline));
        let report = browser.error_report(AppFacts::default(), 5);
        assert!(report.contains("LoadError: Offline\nEngine error: ERROR_UNKNOWN_HOST"));
    }

    #[test]
    fn a_panic_leaves_a_working_browser() {
        // Not `browser()`: the panic hook writes to the directory of the first browser
        // of the process, whichever test that belongs to.
        let (_directory, browser) = browser();
        browser.open("example.com".into(), 0).unwrap();
        let result = catch_unwind(AssertUnwindSafe(|| browser.open(PANIC_TEST.into(), 1)));
        assert!(result.is_err());
        assert_eq!(browser.view(2).host, "example.com");
        assert!(browser.open("example.org".into(), 3).is_ok());
    }

    #[test]
    fn crashes_are_recorded_without_a_browser() {
        let (directory, browser) = browser();
        let path = directory.path().to_string_lossy().into_owned();
        record_crash(path, "native".into(), "signal 11".into(), "#00 0x1 libxul.so".into());
        let native: Vec<_> = browser
            .crash_reports()
            .into_iter()
            .filter(|report| report.source == "native")
            .collect();
        assert_eq!(native[0].details, "#00 0x1 libxul.so");
        browser.clear_crash_reports().unwrap();
        assert!(browser.crash_reports().is_empty());
        assert_eq!(describe_tombstone(vec![1, 2, 3]), None);
    }

    #[test]
    fn known_engines_have_addresses() {
        assert_eq!(
            search_address("Google".into(), "a b".into()).as_deref(),
            Some("https://www.google.com/search?q=a+b")
        );
        assert_eq!(search_address("Nobody".into(), "a".into()), None);
    }
}
