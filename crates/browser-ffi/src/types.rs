//! What crosses the boundary. The types of `browser-core` do so unchanged.

use thiserror::Error;

pub use browser_core::{
    AppFacts, BackAction, EngineEvent, LoadError, NetworkFacts as NetworkState, PageView,
};

#[derive(Debug, Error, uniffi::Error)]
#[uniffi(flat_error)]
pub enum BrowserError {
    #[error("{0}")]
    Refused(String),
    #[error("Could not change the files of the browser: {0}")]
    Storage(String),
}

#[uniffi::remote(Enum)]
pub enum LoadError {
    Offline,
    UnknownHost,
    ConnectionRefused,
    ConnectionLost,
    Timeout,
    BadCertificate,
    Tls,
    Http,
    RedirectLoop,
    PortBlocked,
    LocalNetworkDenied,
    BadContent,
    BadAddress,
    Proxy,
    Unsafe,
    Stopped,
    PageCrashed,
    PageKilled,
    Unknown,
}

#[uniffi::remote(Enum)]
pub enum EngineEvent {
    Started { url: String },
    Progress(u8),
    Location { url: String },
    Title(Option<String>),
    CanGoBack(bool),
    Painted,
    Ended { success: bool },
    Failed { url: Option<String>, error: LoadError, code: String },
    Response { status: u16, address: Option<String> },
    RequestFailed { reason: String },
    Security { secure: bool },
    Download,
    Crashed,
    Killed,
    Tick,
}

#[uniffi::remote(Enum)]
pub enum BackAction {
    Dismissed,
    EngineBack,
    Home,
    LeaveApp,
}

#[uniffi::remote(Record)]
pub struct PageView {
    pub home: bool,
    pub url: String,
    pub host: String,
    pub title: Option<String>,
    pub loading: bool,
    pub progress: u8,
    pub slow: bool,
    pub error: Option<LoadError>,
    pub http_error: Option<u16>,
    pub secure: bool,
    pub ticking: bool,
    pub stop_engine: bool,
}

#[uniffi::remote(Record)]
pub struct NetworkState {
    pub connected: bool,
    pub kind: String,
    pub validated: bool,
    pub captive_portal: bool,
    pub vpn: bool,
    pub metered: bool,
    pub private_dns: String,
}

#[uniffi::remote(Record)]
pub struct AppFacts {
    pub version: String,
    pub engine: String,
    pub apk_sha256: String,
    pub android: String,
    pub device: String,
    pub time: String,
}

pub use browser_core::CrashReport;

#[uniffi::remote(Record)]
pub struct CrashReport {
    pub at: i64,
    pub source: String,
    pub version: String,
    pub summary: String,
    pub details: String,
}
