//! A single tab and its load state machine.
//!
//! ```text
//!            Navigate / LoadStarted
//!   Blank ───────────────────────────► Loading ──HeadParsed──► Interactive
//!                                        ▲ │                       │
//!                    Navigate / Reload / │ └──LoadFinished────┐    │ LoadFinished
//!                    LoadStarted         │    LoadStopped     ▼    ▼ LoadStopped
//!                                        └───────────────── Complete
//!
//!   any live state ──Crashed──► Crashed ──Navigate / Reload──► Loading
//!   any state ──Close──► Closed (terminal)
//! ```
//!
//! Whether the engine holds a page for the tab is a separate flag. A tab without
//! one is `Blank`; if it has an address it is *hibernated*, and any load wakes it.

use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};
use thiserror::Error;
use url::{Position, Url};

use crate::history::NavigationHistory;

const PROGRESS_STARTED: u8 = 10;
const PROGRESS_INTERACTIVE: u8 = 50;
const PROGRESS_MAX_WHILE_LOADING: u8 = 95;
const PROGRESS_DONE: u8 = 100;

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(transparent)]
pub struct TabId(pub u64);

impl fmt::Display for TabId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "tab-{}", self.0)
    }
}

/// Hands out ids that are never reused. Clones share one sequence, so the engine
/// can name a pop-up immediately, while the page is still waiting for it.
#[derive(Clone, Debug, Default)]
pub struct TabIdAllocator(Arc<AtomicU64>);

impl TabIdAllocator {
    pub fn next_id(&self) -> TabId {
        TabId(self.0.fetch_add(1, Ordering::Relaxed) + 1)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TabState {
    /// Nothing has been loaded yet.
    Blank,
    /// A load was requested or has started; no content is available.
    Loading,
    /// The document can be used while subresources are still arriving.
    Interactive,
    Complete,
    /// The page's process or script thread died; only a new load recovers.
    Crashed,
    Closed,
}

/// Everything that can happen to a tab, whether requested by the user or
/// reported by the rendering engine.
#[derive(Clone, Debug, PartialEq)]
pub enum TabInput {
    Navigate(Url),
    Reload,
    Close,
    LoadStarted,
    HeadParsed,
    LoadFinished,
    LoadStopped,
    /// The page asked for one more subresource; only nudges the progress bar.
    ResourceRequested,
    UrlChanged(Url),
    TitleChanged(Option<String>),
    HistoryChanged {
        urls: Vec<Url>,
        current: usize,
    },
    Crashed(String),
}

#[derive(Clone, Debug, Error, PartialEq)]
#[error("{tab} cannot handle {input} while {state:?}")]
pub struct TransitionError {
    pub tab: TabId,
    pub state: TabState,
    pub input: &'static str,
}

/// How far the connection to the current page can be trusted.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Security {
    /// Not known yet, or not a page from the network.
    #[default]
    None,
    /// Plain HTTP.
    Insecure,
    Secure,
    /// The certificate was refused and the page did not load.
    CertificateError,
    /// The user chose to continue despite the certificate.
    CertificateBypassed,
}

impl Security {
    /// Whether a page came from the network, rather than an error message.
    pub fn is_page(self) -> bool {
        matches!(self, Self::Insecure | Self::Secure | Self::CertificateBypassed)
    }
}

/// What the interface shows about a tab besides its load state.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TabDetails {
    pub zoom_percent: u32,
    pub desktop_mode: bool,
    /// Requests blocked on the current page. Starts again with every load.
    pub blocked_requests: u32,
    /// Goes up with every new thumbnail; 0 means there is none.
    pub thumbnail_version: u32,
    /// Unknown again with every load, until the engine reports it.
    pub security: Security,
    /// Ends when the tab moves to another page.
    pub reader_active: bool,
}

impl Default for TabDetails {
    fn default() -> Self {
        Self {
            zoom_percent: 100,
            desktop_mode: false,
            blocked_requests: 0,
            thumbnail_version: 0,
            security: Security::None,
            reader_active: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Tab {
    id: TabId,
    private: bool,
    live: bool,
    /// Value of the session's activation counter when this tab was last in use.
    pub(crate) last_used: u64,
    pub(crate) details: TabDetails,
    state: TabState,
    url: Option<Url>,
    title: Option<String>,
    progress: u8,
    crash_reason: Option<String>,
    history: NavigationHistory,
}

impl Tab {
    pub fn new(id: TabId) -> Self {
        Self {
            id,
            private: false,
            live: false,
            last_used: 0,
            details: TabDetails::default(),
            state: TabState::Blank,
            url: None,
            title: None,
            progress: 0,
            crash_reason: None,
            history: NavigationHistory::default(),
        }
    }

    /// A tab whose traces must never reach the disk.
    pub(crate) fn new_private(id: TabId) -> Self {
        Self { private: true, ..Self::new(id) }
    }

    /// Recreates a tab from a saved session. It is hibernated until loaded.
    pub(crate) fn restored(id: TabId, history: NavigationHistory) -> Self {
        let mut tab = Self::new(id);
        tab.url = history.current().map(|entry| entry.url.clone());
        tab.title = history.current().and_then(|entry| entry.title.clone());
        tab.history = history;
        tab
    }

    /// The same tab under a new id and without a page, for undoing a close.
    pub(crate) fn reopened(mut self, id: TabId) -> Self {
        self.id = id;
        self.hibernate();
        self.details.thumbnail_version = 0;
        self
    }

    pub fn id(&self) -> TabId {
        self.id
    }

    pub fn is_private(&self) -> bool {
        self.private
    }

    /// Whether the engine holds a page for this tab.
    pub fn is_live(&self) -> bool {
        self.live
    }

    /// Whether there is a page to bring back, but only its address is kept.
    pub fn is_hibernated(&self) -> bool {
        !self.live && self.url.is_some()
    }

    pub fn details(&self) -> &TabDetails {
        &self.details
    }

    pub fn state(&self) -> TabState {
        self.state
    }

    pub fn url(&self) -> Option<&Url> {
        self.url.as_ref()
    }

    pub fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }

    /// Load progress from 0 to 100. Never moves backwards within one load.
    pub fn progress(&self) -> u8 {
        self.progress
    }

    pub fn crash_reason(&self) -> Option<&str> {
        self.crash_reason.as_deref()
    }

    pub fn history(&self) -> &NavigationHistory {
        &self.history
    }

    pub fn is_loading(&self) -> bool {
        matches!(self.state, TabState::Loading | TabState::Interactive)
    }

    pub(crate) fn mark_live(&mut self) {
        self.live = true;
    }

    /// Drops everything that belonged to the page itself.
    pub(crate) fn hibernate(&mut self) {
        self.live = false;
        self.state = TabState::Blank;
        self.progress = 0;
        self.crash_reason = None;
        self.details.reader_active = false;
        self.forget_load();
    }

    /// Advances the state machine. Returns whether anything observable changed.
    pub fn apply(&mut self, input: TabInput) -> Result<bool, TransitionError> {
        if self.state == TabState::Closed {
            return Err(self.reject(&input));
        }
        // The engine may still flush events for a page that crashed or was discarded.
        if (self.state == TabState::Crashed || self.is_hibernated())
            && !matches!(input, TabInput::Navigate(_) | TabInput::Reload | TabInput::Close)
        {
            return Err(self.reject(&input));
        }
        if self.url.is_none() && matches!(input, TabInput::Reload) {
            return Err(self.reject(&input));
        }

        let before = (self.state, self.progress, self.details);
        // The engine only reports on, and only loads into, a page that exists.
        self.live = !matches!(input, TabInput::Close);
        match input {
            TabInput::Navigate(url) => {
                self.details.reader_active = false;
                self.url = Some(url);
                self.title = None;
                self.begin_load();
                return Ok(true);
            }
            TabInput::Reload => self.begin_load(),
            TabInput::Close => self.state = TabState::Closed,
            TabInput::LoadStarted => {
                // Already `Loading` when the load was requested through the UI.
                if self.state != TabState::Loading {
                    self.begin_load();
                }
            }
            TabInput::HeadParsed => {
                // Late or duplicate notifications must not reopen a finished load.
                if self.state == TabState::Loading {
                    self.state = TabState::Interactive;
                    self.progress = self.progress.max(PROGRESS_INTERACTIVE);
                }
            }
            TabInput::LoadFinished | TabInput::LoadStopped => {
                if self.is_loading() {
                    self.state = TabState::Complete;
                    self.progress = PROGRESS_DONE;
                }
            }
            TabInput::ResourceRequested => {
                // The engine does not report byte progress, so approach the
                // ceiling asymptotically as requests go out.
                if self.is_loading() {
                    let remaining = PROGRESS_MAX_WHILE_LOADING.saturating_sub(self.progress);
                    self.progress += remaining.div_ceil(12);
                }
            }
            TabInput::UrlChanged(url) => {
                let changed = self.url.as_ref() != Some(&url);
                if !self.url.as_ref().is_some_and(|previous| is_same_page(previous, &url)) {
                    self.details.reader_active = false;
                }
                self.url = Some(url);
                return Ok(changed);
            }
            TabInput::TitleChanged(title) => {
                let changed = self.title != title;
                self.history.set_current_title(title.clone());
                self.title = title;
                return Ok(changed);
            }
            TabInput::HistoryChanged { urls, current } => {
                let previous = self.history.clone();
                self.history.sync(urls, current);
                return Ok(previous != self.history);
            }
            TabInput::Crashed(reason) => {
                self.state = TabState::Crashed;
                self.progress = 0;
                self.crash_reason = Some(reason);
                self.details.reader_active = false;
            }
        }
        Ok(before != (self.state, self.progress, self.details))
    }

    fn begin_load(&mut self) {
        self.state = TabState::Loading;
        self.progress = PROGRESS_STARTED;
        self.crash_reason = None;
        self.forget_load();
    }

    fn forget_load(&mut self) {
        self.details.blocked_requests = 0;
        self.details.security = Security::None;
    }

    fn reject(&self, input: &TabInput) -> TransitionError {
        TransitionError {
            tab: self.id,
            state: self.state,
            input: match input {
                TabInput::Navigate(_) => "Navigate",
                TabInput::Reload => "Reload",
                TabInput::Close => "Close",
                TabInput::LoadStarted => "LoadStarted",
                TabInput::HeadParsed => "HeadParsed",
                TabInput::LoadFinished => "LoadFinished",
                TabInput::LoadStopped => "LoadStopped",
                TabInput::ResourceRequested => "ResourceRequested",
                TabInput::UrlChanged(_) => "UrlChanged",
                TabInput::TitleChanged(_) => "TitleChanged",
                TabInput::HistoryChanged { .. } => "HistoryChanged",
                TabInput::Crashed(_) => "Crashed",
            },
        }
    }
}

/// Whether two addresses differ in nothing but the fragment.
fn is_same_page(a: &Url, b: &Url) -> bool {
    a[..Position::AfterQuery] == b[..Position::AfterQuery]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(path: &str) -> Url {
        Url::parse(&format!("https://example.com/{path}")).unwrap()
    }

    fn tab_after(inputs: impl IntoIterator<Item = TabInput>) -> Tab {
        let mut tab = Tab::new(TabId(1));
        for input in inputs {
            tab.apply(input).unwrap();
        }
        tab
    }

    #[test]
    fn a_normal_load_runs_to_completion() {
        let mut tab = tab_after([TabInput::Navigate(url("a"))]);
        assert_eq!((tab.state(), tab.progress()), (TabState::Loading, 10));
        assert!(!tab.apply(TabInput::LoadStarted).unwrap(), "already loading");
        assert!(tab.apply(TabInput::HeadParsed).unwrap());
        assert_eq!((tab.state(), tab.progress()), (TabState::Interactive, 50));
        assert!(tab.apply(TabInput::LoadFinished).unwrap());
        assert_eq!((tab.state(), tab.progress()), (TabState::Complete, 100));
    }

    #[test]
    fn progress_is_monotonic_and_stops_short_of_done() {
        let mut tab = tab_after([TabInput::Navigate(url("a"))]);
        let mut last = tab.progress();
        for step in 0..500 {
            if step == 200 {
                tab.apply(TabInput::HeadParsed).unwrap();
            }
            tab.apply(TabInput::ResourceRequested).unwrap();
            assert!(tab.progress() >= last);
            last = tab.progress();
        }
        assert_eq!(last, PROGRESS_MAX_WHILE_LOADING);
        tab.apply(TabInput::LoadFinished).unwrap();
        assert!(!tab.apply(TabInput::ResourceRequested).unwrap(), "e.g. a late beacon");
        assert_eq!(tab.progress(), PROGRESS_DONE);
    }

    #[test]
    fn page_initiated_loads_and_late_notifications() {
        let mut tab = tab_after([
            TabInput::Navigate(url("a")),
            TabInput::LoadStarted,
            TabInput::LoadFinished,
        ]);
        assert!(!tab.apply(TabInput::HeadParsed).unwrap());
        assert_eq!(tab.state(), TabState::Complete);
        assert!(tab.apply(TabInput::LoadStarted).unwrap(), "a link was followed");
        assert_eq!((tab.state(), tab.progress()), (TabState::Loading, 10));
    }

    #[test]
    fn crashed_tabs_ignore_the_engine_until_reloaded() {
        let mut tab = tab_after([TabInput::Navigate(url("a")), TabInput::Crashed("oom".into())]);
        assert_eq!(tab.crash_reason(), Some("oom"));
        assert_eq!(tab.apply(TabInput::LoadFinished).unwrap_err().state, TabState::Crashed);
        tab.apply(TabInput::Reload).unwrap();
        assert_eq!((tab.state(), tab.crash_reason()), (TabState::Loading, None));
    }

    #[test]
    fn closed_is_terminal_and_blank_cannot_reload() {
        assert!(Tab::new(TabId(1)).apply(TabInput::Reload).is_err());
        let mut tab = tab_after([TabInput::Close]);
        assert!(tab.apply(TabInput::Navigate(url("a"))).is_err());
        assert!(tab.apply(TabInput::Close).is_err());
    }

    #[test]
    fn metadata_reports_real_changes_only() {
        let mut tab = tab_after([TabInput::Navigate(url("a"))]);
        let history = TabInput::HistoryChanged { urls: vec![url("a"), url("b")], current: 1 };
        assert!(tab.apply(history.clone()).unwrap());
        assert!(!tab.apply(history).unwrap());
        assert!(tab.history().can_go_back());
        assert!(tab.apply(TabInput::TitleChanged(Some("B".into()))).unwrap());
        assert!(!tab.apply(TabInput::TitleChanged(Some("B".into()))).unwrap());
        assert_eq!(tab.history().current().unwrap().title.as_deref(), Some("B"));
        assert!(!tab.apply(TabInput::UrlChanged(url("a"))).unwrap());
    }

    #[test]
    fn discarded_pages_keep_their_address_and_ignore_the_engine() {
        let mut tab = tab_after([
            TabInput::Navigate(url("a")),
            TabInput::TitleChanged(Some("A".into())),
            TabInput::LoadFinished,
        ]);
        assert!(tab.is_live() && !tab.is_hibernated());
        tab.details.zoom_percent = 150;
        tab.details.security = Security::Secure;
        tab.hibernate();
        assert!(tab.is_hibernated());
        assert_eq!((tab.state(), tab.progress()), (TabState::Blank, 0));
        assert_eq!((tab.url(), tab.title()), (Some(&url("a")), Some("A")));
        assert_eq!((tab.details().zoom_percent, tab.details().security), (150, Security::None));

        // Accepting this would leave a tab that seems to load forever.
        assert!(tab.apply(TabInput::LoadStarted).is_err());
        assert!(tab.is_hibernated());
        tab.apply(TabInput::Reload).unwrap();
        assert_eq!((tab.state(), tab.is_live()), (TabState::Loading, true));
    }

    #[test]
    fn a_blank_tab_is_neither_live_nor_hibernated() {
        let mut tab = Tab::new(TabId(1));
        assert!(!tab.is_live() && !tab.is_hibernated());
        assert!(tab.apply(TabInput::Reload).is_err());
        assert!(!tab.is_live());
        tab.apply(TabInput::LoadStarted).unwrap();
        assert!(tab.is_live());
    }

    #[test]
    fn every_load_starts_with_fresh_page_details() {
        let mut tab = tab_after([TabInput::Navigate(url("a"))]);
        tab.details.blocked_requests = 3;
        tab.details.security = Security::Secure;
        assert!(!tab.apply(TabInput::LoadStarted).unwrap(), "still the same load");
        assert_eq!(tab.details().blocked_requests, 3);
        assert!(tab.apply(TabInput::Reload).unwrap(), "the count alone is a change");
        assert_eq!(*tab.details(), TabDetails::default());
    }

    #[test]
    fn the_reader_survives_reloads_and_fragments_but_not_other_pages() {
        let mut tab = tab_after([TabInput::Navigate(url("a")), TabInput::LoadFinished]);
        tab.details.reader_active = true;
        // Showing the reader is itself a reload.
        tab.apply(TabInput::LoadStarted).unwrap();
        tab.apply(TabInput::UrlChanged(url("a#notes"))).unwrap();
        assert!(tab.details().reader_active);
        tab.apply(TabInput::UrlChanged(url("b"))).unwrap();
        assert!(!tab.details().reader_active);
    }
}
