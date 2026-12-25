//! Engine-agnostic browser state.
//!
//! Nothing here knows about GeckoView, Android or FFI. The crate owns the *model*
//! (tabs, history, sessions, downloads, configuration) and announces every change on a
//! typed [`EventBus`]; other crates drive it and render it.

pub mod config;
pub mod crash;
pub mod downloads;
pub mod events;
pub mod external;
pub mod history;
pub mod omnibox;
mod persist;
pub mod search;
pub mod session;
pub mod site;
pub mod tab;

pub use config::{BrowserConfig, ConfigError, DohMode, HOME, Theme, ToolbarPosition};
pub use crash::{CrashReport, CrashReports, LaunchGuard};
pub use downloads::{
    Action, Download, DownloadError, DownloadId, DownloadManager, DownloadResponse, DownloadState,
    NewDownload,
};
pub use events::{BrowserEvent, EventBus};
pub use external::{ExternalLink, Navigation, classify};
pub use history::{HistoryEntry, NavigationHistory};
pub use omnibox::{OmniboxError, resolve_input};
pub use persist::write_atomically;
pub use search::{BUILT_IN_ENGINES, BuiltInEngine, SearchEngine};
pub use session::{MemoryPressure, SessionError, SessionManager, SessionSnapshot, TabSnapshot};
pub use site::site_of;
pub use tab::{
    Security, Tab, TabDetails, TabId, TabIdAllocator, TabInput, TabState, TransitionError,
};
pub use url::Url;
