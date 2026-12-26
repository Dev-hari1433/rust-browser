//! Network policy that sits between the rendering engine and the network.
//!
//! The engine adapter converts each engine request into a [`RequestInfo`], asks
//! the [`PolicyEngine`] for a [`Decision`], and carries it out. The engine looks names
//! up, connects and encrypts by itself; the [`Resolver`] and [`HttpClient`] here serve
//! the browser's own requests, such as filter lists and downloads.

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
mod names;
pub mod policy;
pub mod probe;
pub mod request;
pub mod resolver;
mod scriptlets;
pub mod shields;
mod stats;
pub mod suggest;
#[cfg(test)]
mod testing;
pub mod tracking;

pub use archive::{Archive, ArchiveError, archive};
pub use blocker::{AdblockPolicy, ContentBlocker, Tap};
pub use cache::{CacheControl, CacheKey, Freshness, MemoryCache, StoredResponse, freshness};
pub use certificate::{CertificateError, CertificateInfo};
pub use client::{HttpClient, HttpError, tls_config};
pub use diagnostics::DiagnosticServer;
pub use doh::{DohConfig, DohError};
pub use download::{DownloadError, Transfer, Validator, file_name};
pub use filters::{FilterError, FilterStore, ListInfo, UpdateReport};
pub use log::{LoggedRequest, RequestLog, RequestOutcome};
pub use names::registrable_domain;
pub use policy::{
    BlockReason, Decision, HostBlocklist, HttpsUpgrade, PolicyEngine, PrivateNetworkGuard,
    RequestPolicy,
};
pub use probe::{CheckStage, CheckStep};
pub use request::{RequestInfo, ResourceKind};
pub use resolver::{ResolveError, Resolver};
pub use shields::{Shields, SiteRules};
pub use stats::PolicyStats;
pub use suggest::search_suggestions;
pub use tracking::{TrackingParamPolicy, strip_tracking};
