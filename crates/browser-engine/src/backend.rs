//! The contract between the browser and whatever renders pages.

use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;

use browser_core::{ExternalLink, Security, TabId, TabIdAllocator};
use browser_ext::Extensions;
use browser_net::{ContentBlocker, PolicyEngine};
use image::RgbaImage;
use thiserror::Error;
use url::Url;

use crate::accessibility::{AccessibilityAction, AccessibleNode};
use crate::prompts::{Prompt, PromptAnswer, PromptId};
use crate::surface::SurfaceTarget;

#[derive(Debug, Error)]
pub enum EngineError {
    #[error("a rendering engine already ran in this process and cannot be started again")]
    AlreadyStarted,
    #[error("the engine thread could not be started: {0}")]
    Thread(#[from] std::io::Error),
    #[error("the engine is no longer running")]
    Stopped,
    #[error("the drawing surface could not be used: {0}")]
    Surface(String),
    #[error("there is no drawing surface yet")]
    NoSurface,
    #[error("{0} has no page")]
    NoPage(TabId),
    #[error("script failed: {0}")]
    Script(String),
}

pub type EventSink = Arc<dyn Fn(EngineEvent) + Send + Sync>;

pub struct EngineOptions {
    /// Private directory for cookies, storage and other profile data.
    pub data_dir: PathBuf,
    pub policy: Arc<PolicyEngine>,
    /// Hides what the ads leave behind. Blocking requests is up to `policy`.
    pub blocker: ContentBlocker,
    /// What the user adds to pages.
    pub extensions: Extensions,
    /// Every connection goes through this HTTP proxy. Without it, Servo connects by
    /// itself and looks names up with the system.
    pub proxy_uri: Option<String>,
    pub global_privacy_control: bool,
    /// Shared with the session so pop-ups can be named synchronously.
    pub tab_ids: TabIdAllocator,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TouchPhase {
    Down,
    Move,
    Up,
    Cancel,
}

/// Keys the soft keyboard sends that are not text.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EditKey {
    Backspace,
    Delete,
    Enter,
    Tab,
    Left,
    Right,
    Up,
    Down,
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
}

impl Default for PageOptions {
    fn default() -> Self {
        Self { private: false, zoom: 1.0, desktop: false }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Position {
    pub latitude: f64,
    pub longitude: f64,
    /// In metres.
    pub accuracy: f64,
}

type Reply<T> = Box<dyn FnOnce(Result<T, EngineError>) + Send>;

pub enum EngineCommand {
    /// Start drawing into a surface; also used when a previous one was lost.
    AttachSurface {
        target: SurfaceTarget,
        density: f32,
    },
    ResizeSurface {
        width: u32,
        height: u32,
    },
    /// Stop drawing and release the surface. Pages stay alive.
    DetachSurface,
    /// Whether the user can see the browser. Hidden pages are throttled.
    SetVisible(bool),
    Load {
        tab: TabId,
        url: Url,
        options: PageOptions,
    },
    Reload(TabId),
    Stop(TabId),
    GoBack(TabId),
    GoForward(TabId),
    /// Goes to a page further away in the history: back if negative.
    GoBy {
        tab: TabId,
        steps: i32,
    },
    ActivateTab(Option<TabId>),
    /// Drops the page. A later `Load` of the same tab makes a new one, without the
    /// history of the old.
    CloseTab(TabId),
    /// Raw touch input in surface pixels. Scrolling, flinging, tapping and
    /// pinching are all recognised by the engine from this stream.
    Touch {
        pointer: i32,
        phase: TouchPhase,
        x: f32,
        y: f32,
    },
    InsertText(String),
    PressKey(EditKey),
    /// The long press of a finger, in surface pixels. May lead to a context menu.
    LongPress {
        x: f32,
        y: f32,
    },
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
    /// What pages are told that ask for a dark or light system.
    SetDarkTheme(bool),
    /// Searches the active page. An empty text ends the search.
    Find(String),
    FindNext {
        forward: bool,
    },
    /// Replies with the HTML of the active page as it is now.
    ReadPage {
        reply: Reply<String>,
    },
    /// Loads the page again, but shows this document in its place.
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
    /// Whether to report what pages write to their console.
    ReportConsole(bool),
    /// Replies with a JPEG of the active page.
    Thumbnail {
        max_width: u32,
        reply: Reply<Vec<u8>>,
    },
    ProvidePosition(Result<Position, String>),
    SetAccessibility(bool),
    AccessibilityAction {
        node: u32,
        action: AccessibilityAction,
    },
    /// Replies with the value of the `Cookie` header for a request.
    Cookies {
        url: Url,
        private: bool,
        reply: Reply<Option<String>>,
    },
    /// Replies when it is done. Private pages are not affected.
    ClearBrowsingData {
        /// Cookies and everything else that sites store.
        sites: bool,
        cache: bool,
        reply: Reply<()>,
    },
    /// Forgets what the private pages left in memory, once all of them are closed.
    ClearPrivateData,
    /// Runs a script in the active page and replies with its result as text.
    Evaluate {
        script: String,
        reply: Reply<String>,
    },
    /// Reads back the current frame. Slow: for thumbnails and tests only.
    Capture {
        reply: Reply<RgbaImage>,
    },
}

impl fmt::Debug for EngineCommand {
    /// Names the command only: URLs and typed text must not reach the log.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::AttachSurface { .. } => "AttachSurface",
            Self::ResizeSurface { .. } => "ResizeSurface",
            Self::DetachSurface => "DetachSurface",
            Self::SetVisible(_) => "SetVisible",
            Self::Load { .. } => "Load",
            Self::Reload(_) => "Reload",
            Self::Stop(_) => "Stop",
            Self::GoBack(_) => "GoBack",
            Self::GoForward(_) => "GoForward",
            Self::GoBy { .. } => "GoBy",
            Self::ActivateTab(_) => "ActivateTab",
            Self::CloseTab(_) => "CloseTab",
            Self::Touch { .. } => "Touch",
            Self::InsertText(_) => "InsertText",
            Self::PressKey(_) => "PressKey",
            Self::LongPress { .. } => "LongPress",
            Self::AnswerPrompt { .. } => "AnswerPrompt",
            Self::SetZoom { .. } => "SetZoom",
            Self::SetDesktopMode { .. } => "SetDesktopMode",
            Self::SetDarkTheme(_) => "SetDarkTheme",
            Self::Find(_) => "Find",
            Self::FindNext { .. } => "FindNext",
            Self::ReadPage { .. } => "ReadPage",
            Self::ShowReader { .. } => "ShowReader",
            Self::ShowSaved { .. } => "ShowSaved",
            Self::ReportConsole(_) => "ReportConsole",
            Self::Thumbnail { .. } => "Thumbnail",
            Self::ProvidePosition(_) => "ProvidePosition",
            Self::SetAccessibility(_) => "SetAccessibility",
            Self::AccessibilityAction { .. } => "AccessibilityAction",
            Self::Cookies { .. } => "Cookies",
            Self::ClearBrowsingData { .. } => "ClearBrowsingData",
            Self::ClearPrivateData => "ClearPrivateData",
            Self::Evaluate { .. } => "Evaluate",
            Self::Capture { .. } => "Capture",
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LoadPhase {
    Started,
    HeadParsed,
    Finished,
    Stopped,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConsoleLevel {
    Debug,
    Info,
    Warning,
    Error,
}

/// Emitted on the engine thread, so sinks must return quickly.
#[derive(Clone, Debug, PartialEq)]
pub enum EngineEvent {
    Load {
        tab: TabId,
        phase: LoadPhase,
    },
    UrlChanged {
        tab: TabId,
        url: Url,
    },
    TitleChanged {
        tab: TabId,
        title: Option<String>,
    },
    HistoryChanged {
        tab: TabId,
        urls: Vec<Url>,
        current: usize,
    },
    ResourceRequested {
        tab: TabId,
    },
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
    },
    /// The page closed itself with `window.close()`.
    CloseRequested {
        tab: TabId,
    },
    PageCrashed {
        tab: TabId,
        reason: String,
    },
    /// A page was opened that belongs in the history.
    Visited {
        tab: TabId,
        url: Url,
        title: Option<String>,
    },
    /// A page wrote to its console. Only after [`EngineCommand::ReportConsole`].
    Console {
        tab: TabId,
        level: ConsoleLevel,
        message: String,
    },
    SecurityChanged {
        tab: TabId,
        security: Security,
    },
    /// Only the active page can ask; others get the answer a dismissal would give.
    Prompt {
        tab: TabId,
        id: PromptId,
        prompt: Prompt,
    },
    /// The page no longer needs the answer.
    PromptDismissed {
        id: PromptId,
    },
    /// The active page wants to open another app. The navigation did not happen.
    ExternalLink {
        tab: TabId,
        link: ExternalLink,
    },
    /// The server sent a file instead of a page. It has not been downloaded.
    DownloadRequested {
        tab: TabId,
        url: Url,
        file_name: String,
        mime: Option<String>,
    },
    /// `current` counts from 1 and is 0 if nothing was found.
    FindResult {
        tab: TabId,
        current: u32,
        total: u32,
    },
    /// Whether a finger that was just put down and moves down has nothing to scroll.
    PageAtTop(bool),
    ClipboardWrite(String),
    /// The user allowed the page to read the clipboard; answer the prompt of this id
    /// with its text.
    ClipboardWanted {
        id: PromptId,
    },
    /// Send positions until [`Self::PositionNotWanted`].
    PositionWanted {
        high_accuracy: bool,
    },
    PositionNotWanted,
    AccessibilityTree(Vec<AccessibleNode>),
    KeyboardRequested {
        tab: TabId,
        multiline: bool,
    },
    KeyboardDismissed {
        tab: TabId,
    },
    /// The engine thread ended because of a bug; nothing will render any more.
    Failed {
        reason: String,
    },
}

/// Something that renders web pages. Lives on the engine thread and does not
/// need to be `Send`.
pub trait RenderBackend {
    fn execute(&mut self, command: EngineCommand) -> Result<(), EngineError>;

    /// Lets the engine make progress and draws a frame if one is due. Called
    /// after every batch of commands and whenever the engine's waker fires.
    fn pump(&mut self);
}
