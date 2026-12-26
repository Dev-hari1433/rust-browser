//! What the browser asks of a rendering engine, and what that reports.
//!
//! The engine itself, GeckoView, runs in the Android app. This crate is only the
//! contract, so that everything on this side can be tested without a phone.

mod prompts;

use std::fmt;
use std::sync::Arc;

use browser_core::{EngineEvent as PageEvent, TabId, Url};
use thiserror::Error;

pub use prompts::{DateKind, Permission, Prompt, PromptAnswer, PromptId, SelectOption};

#[derive(Clone, Debug, Error, Eq, PartialEq)]
pub enum EngineError {
    #[error("the engine is no longer running")]
    Stopped,
    /// It could not do what it was asked for, for this reason.
    #[error("{0}")]
    Refused(String),
}

/// How a page is shown. Applied by [`EngineCommand::Load`] before the page loads.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PageOptions {
    /// Keep everything in memory, apart from the normal pages. Cannot change later.
    pub private: bool,
    /// 1.0 is the normal size.
    pub zoom: f32,
    /// Ask for the pages made for computers.
    pub desktop: bool,
    /// Take the place of the current page in the history.
    pub replace: bool,
}

impl Default for PageOptions {
    fn default() -> Self {
        Self { private: false, zoom: 1.0, desktop: false, replace: false }
    }
}

/// What applies to all pages.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EngineSettings {
    /// How to protect DNS, and with which server.
    pub doh: browser_core::DohMode,
    pub doh_endpoint: String,
    /// Tell sites not to sell or share data.
    pub global_privacy_control: bool,
    /// What pages are told that ask for a dark or light system. `None` to follow the phone.
    pub dark: Option<bool>,
    /// Report what pages write to their console.
    pub console: bool,
    /// Give pages less exact answers about this device, except on the sites named here
    /// and their subdomains.
    pub block_fingerprinting: bool,
    pub exact_sites: Vec<String>,
    /// Let the page that plays something go on in the background.
    pub background_playback: bool,
    pub cookies: browser_core::CookieBlocking,
    /// Refuse windows that open although nobody tapped anything.
    pub block_popups: bool,
    /// Let the user zoom where the page forbids it.
    pub force_zoom: bool,
    /// Allow players to use the phone's component for encrypted videos.
    pub protected_media: bool,
    pub pages: PageRules,
}

/// How pages are changed as soon as they start, before their own scripts run. Hosts are
/// given without the ones below them.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct PageRules {
    /// Look up which server is behind the name of a host, to recognise trackers.
    pub uncloak: bool,
    /// Where pages may not run scripts.
    pub scriptless: Vec<String>,
    /// Nowhere, except on the sites in `scripted`.
    pub all_scriptless: bool,
    pub scripted: Vec<String>,
    /// Where to cut ads out of what YouTube's player is told.
    pub youtube_ads: Vec<String>,
    pub youtube_shorts: Vec<String>,
    pub youtube_promoted: Vec<String>,
    pub youtube_members: Vec<String>,
}

pub type Reply<T> = Box<dyn FnOnce(Result<T, EngineError>) + Send>;

pub enum EngineCommand {
    Configure(EngineSettings),
    /// Whether the user can see the browser. Hidden pages are throttled.
    SetVisible(bool),
    Load {
        tab: TabId,
        url: Url,
        options: PageOptions,
        /// The latest one that [`EngineEvent::HistoryChanged`] brought for this tab, to
        /// continue from there. The engine ignores it if it is about another page.
        state: Option<String>,
    },
    Reload(TabId),
    Stop(TabId),
    GoBack(TabId),
    GoForward(TabId),
    /// Goes to any page in the history, counted from 0.
    GoTo {
        tab: TabId,
        index: u32,
    },
    ActivateTab(Option<TabId>),
    /// Drops the page. A later `Load` of the same tab makes a new one, without the
    /// history of the old.
    CloseTab(TabId),
    AnswerPrompt {
        id: PromptId,
        answer: PromptAnswer,
    },
    /// Takes effect at once.
    SetZoom {
        tab: TabId,
        zoom: f32,
    },
    /// Takes full effect when the page is loaded again.
    SetDesktopMode {
        tab: TabId,
        enabled: bool,
    },
    /// Searches the active page. An empty text ends the search.
    Find(String),
    FindNext {
        forward: bool,
    },
    /// Replies with the HTML of the active page as it is now.
    ReadPage {
        reply: Reply<String>,
    },
    /// Shows this document in place of the page, which keeps its address.
    ShowReader {
        tab: TabId,
        html: String,
    },
    /// Opens a saved copy of the page at `url`. Nothing is loaded from there.
    ShowSaved {
        tab: TabId,
        url: Url,
        options: PageOptions,
        html: String,
    },
    /// Replies with a JPEG of the active page.
    Thumbnail {
        max_width: u32,
        reply: Reply<Vec<u8>>,
    },
    /// Replies with the value of the `Cookie` header for a request.
    Cookies {
        url: Url,
        private: bool,
        reply: Reply<Option<String>>,
    },
    /// Writes the rest of an answer that the engine already has into a file. Replies with
    /// the size of the file. What arrives meanwhile is reported as
    /// [`EngineEvent::Received`].
    SaveBody {
        body: u64,
        path: String,
        reply: Reply<u64>,
    },
    /// The answer is not needed any more.
    DropBody(u64),
    /// Replies when it is done. Private pages are not affected.
    ClearBrowsingData {
        /// Cookies and everything else that sites store.
        sites: bool,
        cache: bool,
        reply: Reply<()>,
    },
    /// Deletes cookies and everything else that one site stores. Replies when it is done.
    ClearSite {
        host: String,
        reply: Reply<()>,
    },
    /// Forgets what the private pages left in memory, once all of them are closed.
    ClearPrivateData,
}

impl fmt::Debug for EngineCommand {
    /// Names the command only: URLs and typed text must not reach the log.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Configure(_) => "Configure",
            Self::SetVisible(_) => "SetVisible",
            Self::Load { .. } => "Load",
            Self::Reload(_) => "Reload",
            Self::Stop(_) => "Stop",
            Self::GoBack(_) => "GoBack",
            Self::GoForward(_) => "GoForward",
            Self::GoTo { .. } => "GoTo",
            Self::ActivateTab(_) => "ActivateTab",
            Self::CloseTab(_) => "CloseTab",
            Self::AnswerPrompt { .. } => "AnswerPrompt",
            Self::SetZoom { .. } => "SetZoom",
            Self::SetDesktopMode { .. } => "SetDesktopMode",
            Self::Find(_) => "Find",
            Self::FindNext { .. } => "FindNext",
            Self::ReadPage { .. } => "ReadPage",
            Self::ShowReader { .. } => "ShowReader",
            Self::ShowSaved { .. } => "ShowSaved",
            Self::Thumbnail { .. } => "Thumbnail",
            Self::Cookies { .. } => "Cookies",
            Self::SaveBody { .. } => "SaveBody",
            Self::DropBody(_) => "DropBody",
            Self::ClearBrowsingData { .. } => "ClearBrowsingData",
            Self::ClearSite { .. } => "ClearSite",
            Self::ClearPrivateData => "ClearPrivateData",
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConsoleLevel {
    Debug,
    Info,
    Warning,
    Error,
}

/// What the engine reports.
#[derive(Clone, Debug, PartialEq)]
pub enum EngineEvent {
    /// How the load of a page goes on.
    Page {
        tab: TabId,
        event: PageEvent,
    },
    HistoryChanged {
        tab: TabId,
        urls: Vec<Url>,
        current: usize,
        /// Of the current page, if it has one.
        title: Option<String>,
        /// For a later [`EngineCommand::Load`] of the same tab.
        state: Option<String>,
    },
    /// A page was opened that belongs in the history.
    Visited {
        tab: TabId,
        url: Url,
    },
    /// The request policy stopped a request.
    RequestBlocked {
        tab: Option<TabId>,
        url: Url,
        reason: String,
        /// Whether it was an ad or tracker, rather than merely insecure.
        is_ad: bool,
    },
    /// A page opened a new tab, which already has its own page.
    PopupOpened {
        tab: TabId,
        opener: TabId,
        /// `None` if the opener writes the page itself.
        url: Option<Url>,
    },
    /// The page closed itself with `window.close()`.
    CloseRequested {
        tab: TabId,
    },
    /// A page wrote to its console. Only if [`EngineSettings::console`] is on.
    Console {
        tab: TabId,
        level: ConsoleLevel,
        message: String,
    },
    Prompt {
        tab: TabId,
        id: PromptId,
        prompt: Prompt,
    },
    /// The page no longer needs the answer.
    PromptDismissed {
        id: PromptId,
    },
    /// A page led to an address that is not for the engine. The navigation did not happen.
    ForeignLink {
        tab: TabId,
        url: Url,
        /// Whether the user has just touched something that may lead there.
        is_wanted: bool,
    },
    /// The server sent a file instead of a page.
    DownloadRequested {
        tab: TabId,
        url: Url,
        file_name: String,
        mime: Option<String>,
        total: Option<u64>,
        /// The `ETag` that the server gave the file.
        tag: Option<String>,
        /// For [`EngineCommand::SaveBody`]: the engine keeps the answer until it is told
        /// what to do with it. Without one, the file has to be asked for once more.
        body: Option<u64>,
    },
    /// How much of an answer has been written so far.
    Received {
        body: u64,
        bytes: u64,
    },
    /// `current` counts from 1 and is 0 if nothing was found.
    FindResult {
        tab: TabId,
        current: u32,
        total: u32,
    },
    /// Nothing will render any more.
    Failed {
        reason: String,
    },
}

/// Sends commands to the engine from any thread, without waiting.
#[derive(Clone)]
pub struct EngineHandle(Arc<dyn Fn(EngineCommand) -> Result<(), EngineError> + Send + Sync>);

impl EngineHandle {
    pub fn new(
        execute: impl Fn(EngineCommand) -> Result<(), EngineError> + Send + Sync + 'static,
    ) -> Self {
        Self(Arc::new(execute))
    }

    pub fn send(&self, command: EngineCommand) -> Result<(), EngineError> {
        (self.0)(command)
    }
}
