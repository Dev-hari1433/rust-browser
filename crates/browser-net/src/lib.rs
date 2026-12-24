//! Network policy that sits between the rendering engine and the network.
//!
//! The engine adapter converts each engine request into a [`RequestInfo`], asks
//! the [`PolicyEngine`] for a [`Decision`], and carries it out. Phase 2 content
//! blocking plugs in as one more [`RequestPolicy`].

pub mod cache;
pub mod doh;
pub mod policy;
pub mod request;
mod stats;

pub use cache::{CacheControl, CacheKey, Freshness, MemoryCache, StoredResponse, freshness};
pub use doh::{DohConfig, DohError};
pub use policy::{
    BlockReason, Decision, HostBlocklist, HttpsUpgrade, PolicyEngine, PrivateNetworkGuard,
    RequestPolicy,
};
pub use request::{RequestInfo, ResourceKind};
pub use stats::PolicyStats;
