//! The contract between the browser and whatever renders pages.

use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;

use browser_core::{TabId, TabIdAllocator};
use browser_net::PolicyEngine;
use image::RgbaImage;
use thiserror::Error;
use url::Url;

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
    },
    Reload(TabId),
    Stop(TabId),
    GoBack(TabId),
    GoForward(TabId),
    ActivateTab(Option<TabId>),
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
    ClearBrowsingData,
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
            Self::ActivateTab(_) => "ActivateTab",
            Self::CloseTab(_) => "CloseTab",
            Self::Touch { .. } => "Touch",
            Self::InsertText(_) => "InsertText",
            Self::PressKey(_) => "PressKey",
            Self::ClearBrowsingData => "ClearBrowsingData",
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
