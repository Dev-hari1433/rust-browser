use std::sync::atomic::{AtomicU64, Ordering};

/// Lock-free counters; the policy engine runs on every request.
#[derive(Debug, Default)]
pub(crate) struct Counters {
    pub allowed: AtomicU64,
    pub blocked: AtomicU64,
    pub upgraded: AtomicU64,
    pub cleaned: AtomicU64,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PolicyStats {
    pub allowed: u64,
    pub blocked: u64,
    pub upgraded: u64,
    pub cleaned: u64,
}

impl Counters {
    pub fn snapshot(&self) -> PolicyStats {
        PolicyStats {
            allowed: self.allowed.load(Ordering::Relaxed),
            blocked: self.blocked.load(Ordering::Relaxed),
            upgraded: self.upgraded.load(Ordering::Relaxed),
            cleaned: self.cleaned.load(Ordering::Relaxed),
        }
    }
}
