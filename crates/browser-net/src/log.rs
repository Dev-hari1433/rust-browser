//! What happened to recent requests, for the diagnostics. Never leaves memory, and
//! knows nothing about private tabs.

use std::collections::{HashMap, VecDeque};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::policy::{BlockReason, Decision};
use crate::request::{RequestInfo, ResourceKind};

const MAX_ENTRIES: usize = 500;
/// More hosts than this say nothing new about who tracks the user.
const MAX_HOSTS: usize = 2_000;
const MAX_URL: usize = 2_048;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RequestOutcome {
    Allowed,
    /// By a filter list or the user's own list of hosts.
    Blocked,
    /// Also counts requests that were refused because they could not be upgraded.
    Upgraded,
    PrivateNetwork,
    /// Loaded without tracking parameters.
    Cleaned,
}

impl RequestOutcome {
    fn of(decision: &Decision) -> Self {
        match decision {
            Decision::Allow => Self::Allowed,
            Decision::Clean(_) => Self::Cleaned,
            Decision::Upgrade(_) | Decision::Block(BlockReason::Insecure) => Self::Upgraded,
            Decision::Block(BlockReason::PrivateNetwork) => Self::PrivateNetwork,
            Decision::Block(_) | Decision::Substitute(..) => Self::Blocked,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LoggedRequest {
    /// Counts up, so that a reader can tell what is new.
    pub id: u64,
    pub url: String,
    pub method: String,
    pub kind: ResourceKind,
    pub outcome: RequestOutcome,
    pub at_millis: i64,
}

#[derive(Debug, Default)]
pub struct RequestLog(Mutex<Records>);

#[derive(Debug, Default)]
struct Records {
    /// Whether whole addresses are kept, which only the developer tools need.
    detailed: bool,
    next_id: u64,
    entries: VecDeque<LoggedRequest>,
    blocked_hosts: HashMap<String, u64>,
}

impl RequestLog {
    fn lock(&self) -> MutexGuard<'_, Records> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Turning this off also forgets what was recorded.
    pub fn set_detailed(&self, detailed: bool) {
        let mut records = self.lock();
        records.detailed = detailed;
        if !detailed {
            records.entries.clear();
        }
    }

    pub(crate) fn record(&self, request: &RequestInfo, decision: &Decision) {
        if request.private {
            return;
        }
        let outcome = RequestOutcome::of(decision);
        let mut records = self.lock();
        if outcome == RequestOutcome::Blocked
            && let Some(host) = request.url.host_str()
        {
            if let Some(count) = records.blocked_hosts.get_mut(host) {
                *count += 1;
            } else if records.blocked_hosts.len() < MAX_HOSTS {
                records.blocked_hosts.insert(host.to_owned(), 1);
            }
        }
        if !records.detailed {
            return;
        }
        let id = records.next_id;
        records.next_id += 1;
        if records.entries.len() == MAX_ENTRIES {
            records.entries.pop_front();
        }
        records.entries.push_back(LoggedRequest {
            id,
            url: request.url.as_str().chars().take(MAX_URL).collect(),
            method: request.method.clone(),
            kind: request.kind,
            outcome,
            at_millis: now_millis(),
        });
    }

    /// The latest first.
    pub fn entries(&self, limit: usize) -> Vec<LoggedRequest> {
        self.lock().entries.iter().rev().take(limit).cloned().collect()
    }

    /// The hosts that were blocked most often since the start, with how often.
    pub fn top_blocked(&self, limit: usize) -> Vec<(String, u64)> {
        let mut hosts: Vec<_> =
            self.lock().blocked_hosts.iter().map(|(host, count)| (host.clone(), *count)).collect();
        hosts.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        hosts.truncate(limit);
        hosts
    }

    pub fn clear(&self) {
        let mut records = self.lock();
        records.entries.clear();
        records.blocked_hosts.clear();
    }
}

fn now_millis() -> i64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    i64::try_from(now.as_millis()).unwrap_or(i64::MAX)
}

#[cfg(test)]
mod tests {
    use url::Url;

    use super::*;

    fn request(url: &str) -> RequestInfo {
        RequestInfo {
            kind: ResourceKind::Script,
            ..RequestInfo::document(Url::parse(url).unwrap())
        }
    }

    fn blocked() -> Decision {
        Decision::Block(BlockReason::Filter("ads.example".into()))
    }

    #[test]
    fn counts_hosts_always_and_keeps_addresses_only_for_developers() {
        let log = RequestLog::default();
        log.record(&request("https://b.example/1"), &blocked());
        log.record(&request("https://a.example/1"), &blocked());
        log.record(&request("https://a.example/2"), &blocked());
        log.record(&request("https://fine.example/"), &Decision::Allow);
        assert_eq!(log.top_blocked(5), [("a.example".to_owned(), 2), ("b.example".to_owned(), 1)]);
        assert_eq!(log.top_blocked(1).len(), 1);
        assert!(log.entries(10).is_empty());

        log.set_detailed(true);
        log.record(&request("https://fine.example/x"), &Decision::Allow);
        log.record(&request("http://10.0.0.1/"), &Decision::Block(BlockReason::PrivateNetwork));
        let outcomes: Vec<_> = log.entries(10).iter().map(|entry| entry.outcome).collect();
        assert_eq!(outcomes, [RequestOutcome::PrivateNetwork, RequestOutcome::Allowed]);
        log.set_detailed(false);
        assert!(log.entries(10).is_empty());
    }

    #[test]
    fn private_requests_leave_no_trace_and_old_ones_make_room() {
        let log = RequestLog::default();
        log.set_detailed(true);
        let private = RequestInfo { private: true, ..request("https://ads.example/") };
        log.record(&private, &blocked());
        assert!(log.entries(10).is_empty() && log.top_blocked(10).is_empty());
        for _ in 0..MAX_ENTRIES + 5 {
            log.record(&request("https://a.example/"), &Decision::Allow);
        }
        let entries = log.entries(usize::MAX);
        assert_eq!((entries.len(), entries[0].id), (MAX_ENTRIES, MAX_ENTRIES as u64 + 4));
    }
}
