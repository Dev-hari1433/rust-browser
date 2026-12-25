//! Network policy that sits between the rendering engine and the network.
//!
//! The engine adapter converts each engine request into a [`RequestInfo`], asks
//! the [`PolicyEngine`] for a [`Decision`], and carries it out. Requests that are
//! allowed leave through the [`ProxyServer`], which looks names up privately and
//! keeps public sites out of the local network.

pub mod archive;
pub mod blocker;
pub mod cache;
pub mod certificate;
pub mod client;
mod css;
pub mod diagnostics;
pub mod doh;
pub mod download;
pub mod filters;
mod log;
pub mod policy;
pub mod proxy;
pub mod request;
pub mod resolver;
mod stats;
pub mod suggest;
#[cfg(test)]
mod testing;
pub mod tracking;

pub use archive::{Archive, ArchiveError, archive};
pub use blocker::{AdblockPolicy, ContentBlocker};
pub use cache::{CacheControl, CacheKey, Freshness, MemoryCache, StoredResponse, freshness};
pub use certificate::{CertificateError, CertificateInfo};
pub use client::{HttpClient, HttpError, tls_config};
pub use diagnostics::DiagnosticServer;
pub use doh::{DohConfig, DohError};
pub use download::{DownloadError, Transfer, Validator};
pub use filters::{FilterError, FilterStore, ListInfo, UpdateReport};
pub use log::{LoggedRequest, RequestLog, RequestOutcome};
pub use policy::{
    BlockReason, Decision, HostBlocklist, HttpsUpgrade, PolicyEngine, PrivateNetworkGuard,
    RequestPolicy,
};
pub use proxy::ProxyServer;
pub use request::{RequestInfo, ResourceKind};
pub use resolver::{ResolveError, Resolver};
pub use stats::PolicyStats;
pub use suggest::search_suggestions;
pub use tracking::{TrackingParamPolicy, strip_tracking};
