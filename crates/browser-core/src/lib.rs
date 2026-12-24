//! Engine-agnostic browser state.
//!
//! Nothing here knows about Servo, Android or FFI. The crate owns the *model*
//! (tabs, history, sessions, configuration) and announces every change on a
//! typed [`EventBus`]; other crates drive it and render it.

pub mod config;
pub mod events;
pub mod history;
pub mod omnibox;
mod persist;
pub mod session;
pub mod site;
pub mod tab;

pub use config::{BrowserConfig, ConfigError, DohMode, SearchEngine};
pub use events::{BrowserEvent, EventBus};
pub use history::{HistoryEntry, NavigationHistory};
pub use omnibox::{OmniboxError, resolve_input};
pub use persist::write_atomically;
pub use session::{SessionError, SessionManager, SessionSnapshot, TabSnapshot};
pub use site::site_of;
pub use tab::{Tab, TabId, TabIdAllocator, TabInput, TabState, TransitionError};
pub use url::Url;
