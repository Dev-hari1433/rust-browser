//! What developers can look at: the console of pages, and a report of everything.

use std::collections::VecDeque;
use std::sync::atomic::Ordering;
use std::sync::{Mutex, MutexGuard, PoisonError};

use serde_json::{Value, json};
use tokio::task::JoinHandle;

use crate::browser::StartClock;
use crate::services::Services;
use crate::types::{ConsoleLevel, ConsoleMessage, VersionInfo};

const MAX_MESSAGES: usize = 300;
const REPORTED_REQUESTS: usize = 100;
const REPORTED_HOSTS: usize = 20;

/// The latest console messages of all pages, except private ones.
#[derive(Default)]
pub(crate) struct ConsoleLog(Mutex<(u64, VecDeque<ConsoleMessage>)>);

impl ConsoleLog {
    fn lock(&self) -> MutexGuard<'_, (u64, VecDeque<ConsoleMessage>)> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn add(&self, level: ConsoleLevel, text: String) {
        let (next_id, messages) = &mut *self.lock();
        *next_id += 1;
        if messages.len() == MAX_MESSAGES {
            messages.pop_front();
        }
        messages.push_back(ConsoleMessage { id: *next_id, level, text });
    }

    /// The latest first.
    pub fn messages(&self) -> Vec<ConsoleMessage> {
        self.lock().1.iter().rev().cloned().collect()
    }

    pub fn clear(&self) {
        self.lock().1.clear();
    }
}

/// The diagnostic server while it runs. Stops when dropped.
pub(crate) struct Server {
    pub address: String,
    pub task: JoinHandle<()>,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.task.abort();
    }
}

pub(crate) fn version_info() -> VersionInfo {
    VersionInfo {
        core: env!("CARGO_PKG_VERSION").to_owned(),
        // Pinned to exactly this version in the workspace.
        servo: "0.9.0".to_owned(),
        rust: env!("BUILT_WITH").to_owned(),
        target: env!("BUILT_FOR").to_owned(),
    }
}

/// Everything the diagnostic pages show, as JSON. Addresses are only in it while the
/// developer tools are on, because nothing records them otherwise.
pub(crate) fn report(services: &Services, clock: StartClock) -> String {
    let performance = clock.performance();
    let version = version_info();
    let policy = services.policy.stats();
    let log = services.policy.log();
    let hosts = log.top_blocked(REPORTED_HOSTS);
    let requests = log.entries(REPORTED_REQUESTS);
    let report = json!({
        "version": { "app": version.core, "servo": version.servo, "rust": version.rust,
                     "target": version.target },
        "performance": {
            "startup_ms": performance.startup_millis,
            "frames": performance.frames,
            "slow_frames": performance.slow_frames,
            "median_frame_us": performance.median_frame_micros,
            "p95_frame_us": performance.p95_frame_micros,
            "refresh_period_us": performance.refresh_period_micros,
            "resident_mb": performance.resident_megabytes,
        },
        "tabs": {
            "live": services.live_tabs.load(Ordering::Relaxed),
            "hibernated": services.hibernated_tabs.load(Ordering::Relaxed),
        },
        "requests": {
            "allowed": policy.allowed,
            "blocked": policy.blocked,
            "upgraded": policy.upgraded,
            "cleaned": policy.cleaned,
            "blocked_since_installation": services.blocked_total().0,
            "top_blocked_hosts": hosts
                .into_iter()
                .map(|(host, count)| json!({ "host": host, "count": count }))
                .collect::<Value>(),
            "latest": requests
                .into_iter()
                .map(|request| json!({
                    "method": request.method,
                    "url": request.url,
                    "outcome": format!("{:?}", request.outcome),
                    "at_ms": request.at_millis,
                }))
                .collect::<Value>(),
        },
        "filter_lists": services.filters.info().into_iter().map(|list| json!({
            "name": list.name,
            "version": list.version,
            "updated_at": list.updated_at,
            "rules": list.rules,
        })).collect::<Value>(),
        "console": services.console.messages().into_iter().map(|message| json!({
            "level": format!("{:?}", message.level),
            "text": message.text,
        })).collect::<Value>(),
    });
    report.to_string()
}

#[cfg(test)]
#[expect(clippy::indexing_slicing)]
mod tests {
    use super::*;

    #[test]
    fn the_console_keeps_the_latest_messages() {
        let console = ConsoleLog::default();
        for number in 0..MAX_MESSAGES + 2 {
            console.add(ConsoleLevel::Info, number.to_string());
        }
        let messages = console.messages();
        assert_eq!(messages.len(), MAX_MESSAGES);
        assert_eq!(messages[0].text, (MAX_MESSAGES + 1).to_string());
        console.clear();
        assert!(console.messages().is_empty());
    }

    #[test]
    fn the_version_is_known() {
        let version = version_info();
        assert!(version.rust.starts_with("rustc ") && version.target.contains('-'), "{version:?}");
    }
}
