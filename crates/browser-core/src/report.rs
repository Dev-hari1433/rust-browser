//! The text behind "Copy error report": everything needed to understand a failed load
//! from afar, and nothing about the page beyond its host.

use std::fmt::Write;

use crate::load::{LoadFacts, PageView};

/// What Android says about the connection.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct NetworkFacts {
    pub connected: bool,
    /// Such as `Wi-Fi` or `mobile data`.
    pub kind: String,
    /// Whether Android itself reached the internet through it.
    pub validated: bool,
    /// Whether the network wants a sign-in first.
    pub captive_portal: bool,
    pub vpn: bool,
    pub metered: bool,
    /// Android's own Private DNS setting.
    pub private_dns: String,
}

/// What the app says about itself and the phone.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct AppFacts {
    pub version: String,
    pub engine: String,
    pub apk_sha256: String,
    pub android: String,
    pub device: String,
    pub time: String,
}

pub fn error_report(
    page: &PageView,
    load: &LoadFacts,
    network: &NetworkFacts,
    dns: &str,
    app: &AppFacts,
) -> String {
    let error = page.error.map_or_else(|| "none".to_owned(), |error| format!("{error:?}"));
    let state = if page.home {
        "start page"
    } else if page.slow {
        "still waiting"
    } else if page.loading {
        "loading"
    } else if page.error.is_some() {
        "failed"
    } else {
        "shown"
    };
    let scheme = page.url.split(':').next().unwrap_or_default();
    let unknown = || "not reported".to_owned();
    let status = match load.status {
        Some(status) => status.to_string(),
        // Only a failed load says that there was no answer.
        None if page.error.is_none() => "not reported".to_owned(),
        None => "no answer".to_owned(),
    };
    let tls = match (scheme, load.secure) {
        ("https", true) => "verified",
        ("https", false) => "not established",
        _ => "not used",
    };
    let connection = if network.connected { network.kind.as_str() } else { "none" };

    let mut text = String::from("Rust Browser error report\n");
    for (name, value) in [
        ("Host", page.host.clone()),
        ("State", state.to_owned()),
        ("LoadError", error),
        ("Engine error", load.engine_code.clone().unwrap_or_else(|| "none".to_owned())),
        ("Engine details", load.reason.clone().unwrap_or_else(|| "none".to_owned())),
        ("HTTP status", status),
        ("TLS", tls.to_owned()),
        ("Server", load.server.clone().unwrap_or_else(unknown)),
        ("First paint", milliseconds(load.painted_after)),
        ("Load ended", milliseconds(load.ended_after)),
        ("Network", connection.to_owned()),
        ("Internet checked by Android", yes(network.validated)),
        ("Sign-in page", yes(network.captive_portal)),
        ("VPN", yes(network.vpn)),
        ("Metered", yes(network.metered)),
        ("Android Private DNS", network.private_dns.clone()),
        ("Browser DNS", dns.to_owned()),
        ("App", app.version.clone()),
        ("Engine", app.engine.clone()),
        ("APK SHA-256", app.apk_sha256.clone()),
        ("Android", app.android.clone()),
        ("Device", app.device.clone()),
        ("Time", app.time.clone()),
    ] {
        // Values from outside must not be able to look like further lines.
        let value: String = value.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
        let _ = writeln!(text, "{name}: {value}");
    }
    text
}

fn yes(value: bool) -> String {
    if value { "yes" } else { "no" }.to_owned()
}

fn milliseconds(value: Option<u64>) -> String {
    value.map_or_else(|| "never".to_owned(), |value| format!("after {value} ms"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::load::{EngineEvent, LoadError, PageLoad};

    #[test]
    fn a_report_explains_the_failure_without_the_whole_address() {
        let mut page = PageLoad::default();
        let url = "https://bank.example/account?id=secret";
        page.request(url, 0);
        page.handle(EngineEvent::Started { url: url.into() }, 0);
        page.handle(EngineEvent::RequestFailed { reason: "NS_ERROR_X\nApp: fake".into() }, 5);
        let view = page.handle(
            EngineEvent::Failed {
                url: Some(url.into()),
                error: LoadError::ConnectionRefused,
                code: "ERROR_CONNECTION_REFUSED".into(),
            },
            10,
        );
        let network =
            NetworkFacts { connected: true, kind: "mobile data".into(), ..Default::default() };
        let app = AppFacts { version: "1.0".into(), ..Default::default() };
        let report = error_report(&view, page.facts(), &network, "the phone\'s own", &app);
        for line in [
            "Host: bank.example",
            "State: failed",
            "LoadError: ConnectionRefused",
            "Engine error: ERROR_CONNECTION_REFUSED",
            "Engine details: NS_ERROR_X App: fake",
            "HTTP status: no answer",
            "TLS: not established",
            "Network: mobile data",
            "App: 1.0",
        ] {
            assert!(report.lines().any(|found| found == line), "{line} is not in\n{report}");
        }
        assert!(!report.contains("secret") && !report.contains("account"));
    }

    #[test]
    fn a_page_that_works_can_be_reported_too() {
        let mut page = PageLoad::default();
        page.request("https://a.example/", 0);
        page.handle(EngineEvent::Started { url: "https://a.example/".into() }, 0);
        page.handle(EngineEvent::Response { status: 200, address: Some("192.0.2.1".into()) }, 1);
        page.handle(EngineEvent::Security { secure: true }, 1);
        page.handle(EngineEvent::Painted, 250);
        let view = page.handle(EngineEvent::Ended { success: true }, 400);
        let report =
            error_report(&view, page.facts(), &NetworkFacts::default(), "", &AppFacts::default());
        for line in [
            "State: shown",
            "LoadError: none",
            "HTTP status: 200",
            "TLS: verified",
            "Server: 192.0.2.1",
            "First paint: after 250 ms",
            "Load ended: after 400 ms",
            "Network: none",
        ] {
            assert!(report.lines().any(|found| found == line), "{line} is not in\n{report}");
        }
    }
}
