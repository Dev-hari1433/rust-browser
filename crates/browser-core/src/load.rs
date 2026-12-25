//! What happens to the page on screen, from the request until it is shown or has failed.
//!
//! The engine reports facts, the app passes them on together with the time, and this
//! module decides what the user sees. It guarantees that every load ends: with content,
//! or with a [`LoadError`] that says why there is none.

use url::Url;

/// How long a page may show nothing before the user is told, in milliseconds.
pub const SLOW_AFTER: u64 = 15_000;
/// How long a page may show nothing at all.
pub const GIVE_UP_AFTER: u64 = 60_000;
/// How long the engine has to explain a load that ended without content.
const EXPLAIN_WITHIN: u64 = 1_000;

/// Why there is no page. The names appear in error reports.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LoadError {
    /// The phone has no connection.
    Offline,
    UnknownHost,
    ConnectionRefused,
    /// Reset or cut off while it was in use.
    ConnectionLost,
    Timeout,
    /// The server's certificate is not valid for this site, or not trusted.
    BadCertificate,
    /// The secure connection failed for another reason.
    Tls,
    /// The server answered with an error and nothing to show.
    Http,
    RedirectLoop,
    PortBlocked,
    /// Android did not allow a connection to a device nearby.
    LocalNetworkDenied,
    BadContent,
    BadAddress,
    Proxy,
    /// On a list of dangerous sites.
    Unsafe,
    /// The user's own rules do not allow the page.
    Blocked,
    /// The page would not be encrypted, and the user only wants pages that are.
    Insecure,
    Stopped,
    PageCrashed,
    /// Android ended the page to get memory back.
    PageKilled,
    Unknown,
}

impl LoadError {
    /// Without a connection, every other network error is only a consequence.
    fn with_network(self, online: bool) -> Self {
        match self {
            Self::UnknownHost
            | Self::ConnectionRefused
            | Self::ConnectionLost
            | Self::Timeout
            | Self::Proxy
            | Self::Unknown
                if !online =>
            {
                Self::Offline
            }
            other => other,
        }
    }

    /// Whether the engine has to open the page's session again.
    pub fn is_crash(self) -> bool {
        matches!(self, Self::PageCrashed | Self::PageKilled)
    }

    /// Whether the same site might answer without encryption.
    pub fn may_be_encryption(self) -> bool {
        matches!(
            self,
            Self::ConnectionRefused
                | Self::ConnectionLost
                | Self::Timeout
                | Self::BadCertificate
                | Self::Tls
        )
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum EngineEvent {
    Started {
        url: String,
    },
    Progress(u8),
    /// The engine shows another address now.
    Location {
        url: String,
    },
    Title(Option<String>),
    /// The first text or picture of the page is on screen.
    Painted,
    Ended {
        success: bool,
    },
    /// `code` is the engine's name for the error.
    Failed {
        url: Option<String>,
        error: LoadError,
        code: String,
    },
    /// The server's answer to the request for the page itself.
    Response {
        status: u16,
        address: Option<String>,
    },
    /// The engine's own words about a failed request.
    RequestFailed {
        reason: String,
    },
    Security {
        secure: bool,
    },
    /// The browser itself stopped the request for the page.
    Refused {
        url: String,
        error: LoadError,
    },
    /// The address turned out to be a file, which this version does not keep.
    Download,
    /// Asked whether to leave the page or to send a form again, the user said no.
    Kept,
    Crashed,
    Killed,
    /// Nothing happened; time went by.
    Tick,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum Phase {
    /// The start page.
    #[default]
    Home,
    Loading,
    Shown,
    Failed(LoadError),
}

/// Facts about one load, for the error report.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct LoadFacts {
    pub status: Option<u16>,
    pub server: Option<String>,
    pub engine_code: Option<String>,
    pub reason: Option<String>,
    pub secure: bool,
    /// Milliseconds from the request.
    pub painted_after: Option<u64>,
    pub ended_after: Option<u64>,
}

/// What the user sees.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PageView {
    pub home: bool,
    /// For the address bar. Empty on the start page.
    pub url: String,
    pub host: String,
    pub title: Option<String>,
    /// Whether to show the progress bar and offer Stop instead of Reload.
    pub loading: bool,
    pub progress: u8,
    /// Nothing has been shown for [`SLOW_AFTER`].
    pub slow: bool,
    pub error: Option<LoadError>,
    /// The page is shown, but the server called it an error.
    pub http_error: Option<u16>,
    pub secure: bool,
    /// Whether time matters: send [`EngineEvent::Tick`] about twice a second.
    pub ticking: bool,
    /// The engine should stop loading. Only set in the answer to one event.
    pub stop_engine: bool,
}

#[derive(Debug)]
pub struct PageLoad {
    phase: Phase,
    /// The page being loaded, or that was asked for last.
    requested: Option<String>,
    /// The page the engine shows, which stays there if the next one fails.
    committed: Option<String>,
    title: Option<String>,
    online: bool,
    progress: u8,
    requested_at: u64,
    /// When the wait began that the user can see, which redirects by scripts prolong.
    waiting_since: u64,
    last_progress: u64,
    /// Whether the engine has begun with this load. Before that, its messages are
    /// about the one before.
    begun: bool,
    painted: bool,
    ended_without_content: Option<u64>,
    /// What the browser refused to load, which the engine may only mention afterwards.
    refused: Option<(String, LoadError)>,
    facts: LoadFacts,
    /// The facts about the page in `committed`, for when a later load fails.
    committed_facts: LoadFacts,
}

impl Default for PageLoad {
    fn default() -> Self {
        Self {
            phase: Phase::Home,
            requested: None,
            committed: None,
            title: None,
            online: true,
            progress: 0,
            requested_at: 0,
            waiting_since: 0,
            last_progress: 0,
            begun: false,
            painted: false,
            ended_without_content: None,
            refused: None,
            facts: LoadFacts::default(),
            committed_facts: LoadFacts::default(),
        }
    }
}

impl PageLoad {
    /// The user asked for an address.
    pub fn request(&mut self, url: &str, now: u64) {
        self.restart(url.to_owned(), now);
        self.waiting_since = now;
        self.begun = false;
        self.refused = None;
    }

    /// The engine shows a document that did not come from the network, such as an article
    /// in the reader or a new window. `url` is what it stands for.
    pub fn show(&mut self, url: &str) {
        self.restart(url.to_owned(), 0);
        self.committed = Some(url.to_owned());
        self.phase = Phase::Shown;
    }

    /// The user pressed Stop.
    pub fn stop(&mut self) {
        if self.phase == Phase::Loading {
            if self.painted {
                self.phase = Phase::Shown;
            } else {
                self.phase = Phase::Failed(LoadError::Stopped);
            }
        }
    }

    /// Whether there is an error page in front of an older page.
    pub fn covers_a_page(&self) -> bool {
        matches!(self.phase, Phase::Failed(error) if !error.is_crash()) && self.shows_older_page()
    }

    /// Takes such an error page away and returns the address behind it. The engine may
    /// have left only a picture of that page, so it should be loaded again.
    pub fn dismiss_error(&mut self) -> Option<String> {
        if !self.covers_a_page() {
            return None;
        }
        self.show_committed();
        self.committed.clone()
    }

    /// Whether the engine shows the page in the address bar, rather than still the one
    /// before.
    pub fn is_committed(&self) -> bool {
        self.committed.is_some() && self.committed == self.requested
    }

    fn go_home(&mut self) {
        *self = Self { online: self.online, ..Self::default() };
    }

    pub fn set_online(&mut self, online: bool) {
        self.online = online;
    }

    pub fn facts(&self) -> &LoadFacts {
        &self.facts
    }

    /// Takes in what the engine reports and returns what to show.
    pub fn handle(&mut self, event: EngineEvent, now: u64) -> PageView {
        let mut stop_engine = false;
        // The engine has an empty page of its own behind the start page.
        if self.phase != Phase::Home {
            stop_engine = self.apply(event, now);
        }
        PageView { stop_engine, ..self.view(now) }
    }

    fn apply(&mut self, event: EngineEvent, now: u64) -> bool {
        let loading = self.phase == Phase::Loading;
        match event {
            EngineEvent::Started { url } => {
                if is_internal(&url) {
                    return false;
                }
                if let Some((refused, error)) = &self.refused
                    && *refused == url
                {
                    let error = *error;
                    self.restart(url, now);
                    self.phase = Phase::Failed(error);
                    return false;
                }
                let waiting_since = self.waiting_since;
                let still_waiting = loading && !self.painted;
                if !loading || self.begun {
                    self.restart(url, now);
                } else {
                    self.requested = Some(url);
                }
                // A chain of redirects by scripts is one long wait for the user.
                self.waiting_since = if still_waiting { waiting_since } else { now };
                self.begun = true;
            }
            EngineEvent::Progress(progress) if loading && self.begun => {
                if progress > self.progress {
                    self.progress = progress.min(100);
                    self.last_progress = now;
                }
            }
            EngineEvent::Location { url } if !is_internal(&url) => {
                let failed = matches!(self.phase, Phase::Failed(_));
                // Without a load, the page only gave itself another address.
                if loading && self.committed.as_ref() != Some(&url) {
                    self.title = None;
                }
                self.committed = Some(url.clone());
                self.refused = None;
                if !failed {
                    self.requested = Some(url);
                }
            }
            EngineEvent::Title(title) => self.title = title.filter(|title| !title.is_empty()),
            // Slow phones may draw a page only after all of it has arrived.
            EngineEvent::Painted if self.begun && (loading || self.phase == Phase::Shown) => {
                self.painted = true;
                self.last_progress = now;
                self.facts.painted_after.get_or_insert(now.saturating_sub(self.requested_at));
            }
            EngineEvent::Ended { success } if loading && self.begun => self.end(success, now),
            EngineEvent::Failed { url, error, code } => self.fail(url, error, code),
            EngineEvent::Response { status, address } => {
                self.facts.status = Some(status);
                self.facts.server = address;
            }
            EngineEvent::RequestFailed { reason } => self.facts.reason = Some(reason),
            EngineEvent::Security { secure } => self.facts.secure = secure,
            EngineEvent::Refused { url, error } => {
                self.requested = Some(url.clone());
                self.phase = Phase::Failed(error);
                self.refused = Some((url, error));
            }
            // Links in a page ask before a load begins, and then there is nothing to undo.
            EngineEvent::Kept if !loading => {}
            EngineEvent::Download | EngineEvent::Kept => {
                if self.committed.is_some() {
                    self.show_committed();
                } else {
                    self.go_home();
                }
            }
            EngineEvent::Crashed => self.phase = Phase::Failed(LoadError::PageCrashed),
            EngineEvent::Killed => self.phase = Phase::Failed(LoadError::PageKilled),
            EngineEvent::Tick if loading => return self.tick(now),
            _ => {}
        }
        false
    }

    fn end(&mut self, success: bool, now: u64) {
        self.facts.ended_after = Some(now.saturating_sub(self.requested_at));
        let refused = self.facts.status.is_some_and(is_error_status) && !self.painted;
        if success && refused {
            // Give the last picture of a short page a moment to arrive.
            self.ended_without_content = Some(now);
        } else if success || self.painted {
            self.phase = Phase::Shown;
        } else {
            self.ended_without_content = Some(now);
        }
    }

    fn fail(&mut self, url: Option<String>, error: LoadError, code: String) {
        // Whatever went wrong first is the reason, such as the user pressing Stop.
        if matches!(self.phase, Phase::Failed(_)) {
            return;
        }
        if let Some(url) = url.filter(|url| !is_internal(url)) {
            self.requested = Some(url);
        }
        self.facts.engine_code = Some(code);
        let refused = self.facts.status.is_some_and(is_error_status);
        let error = if error == LoadError::Unknown && refused { LoadError::Http } else { error };
        self.phase = Phase::Failed(error.with_network(self.online));
    }

    /// Returns whether the engine should give up as well.
    fn tick(&mut self, now: u64) -> bool {
        if self.ended_without_content.is_some_and(|at| now.saturating_sub(at) >= EXPLAIN_WITHIN) {
            let refused = self.facts.status.is_some_and(is_error_status);
            if self.painted {
                self.phase = Phase::Shown;
            } else if refused {
                self.phase = Phase::Failed(LoadError::Http);
            } else if self.shows_older_page() {
                // Such as an answer without content: the page before it stays.
                self.show_committed();
            } else {
                self.phase = Phase::Failed(LoadError::Unknown.with_network(self.online));
            }
            return false;
        }
        if self.painted {
            // Something in the page never finishes. That is no reason for an endless bar.
            if now.saturating_sub(self.last_progress) >= SLOW_AFTER {
                self.phase = Phase::Shown;
            }
            return false;
        }
        if now.saturating_sub(self.waiting_since) >= GIVE_UP_AFTER {
            self.phase = Phase::Failed(LoadError::Timeout.with_network(self.online));
            return true;
        }
        false
    }

    pub fn view(&self, now: u64) -> PageView {
        let home = self.phase == Phase::Home;
        let loading = self.phase == Phase::Loading;
        let url = if home { "" } else { self.requested.as_deref().unwrap_or_default() };
        let error = match self.phase {
            Phase::Failed(error) => Some(error),
            _ => None,
        };
        PageView {
            home,
            url: url.to_owned(),
            host: host_of(url),
            title: self.title.clone(),
            loading,
            progress: self.progress,
            slow: loading && !self.painted && now.saturating_sub(self.waiting_since) >= SLOW_AFTER,
            error,
            http_error: self
                .facts
                .status
                .filter(|status| self.phase == Phase::Shown && is_error_status(*status)),
            secure: self.phase == Phase::Shown && self.facts.secure,
            ticking: loading,
            stop_engine: false,
        }
    }

    fn restart(&mut self, url: String, now: u64) {
        let on_page = matches!(self.phase, Phase::Loading | Phase::Shown);
        if on_page && self.committed.is_some() && self.committed == self.requested {
            self.committed_facts = self.facts.clone();
        }
        self.phase = Phase::Loading;
        self.requested = Some(url);
        self.progress = 0;
        self.requested_at = now;
        self.last_progress = now;
        self.painted = false;
        self.ended_without_content = None;
        self.facts = LoadFacts::default();
    }

    /// Whether the engine still has a page from before the one that failed.
    fn shows_older_page(&self) -> bool {
        self.committed.is_some() && self.committed != self.requested
    }

    fn show_committed(&mut self) {
        self.requested.clone_from(&self.committed);
        self.facts = self.committed_facts.clone();
        self.phase = Phase::Shown;
    }
}

/// Pages that the engine loads for its own purposes, or that the app wrote for it.
fn is_internal(url: &str) -> bool {
    url.is_empty()
        || url == "about:blank"
        || url.starts_with("file:")
        || url.starts_with("about:neterror")
}

fn is_error_status(status: u16) -> bool {
    status >= 400
}

fn host_of(url: &str) -> String {
    let host = Url::parse(url).ok().and_then(|url| url.host_str().map(str::to_owned));
    host.unwrap_or_else(|| url.split(['?', '#']).next().unwrap_or_default().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "https://a.example/";
    const B: &str = "https://b.example/x";

    fn started(url: &str) -> EngineEvent {
        EngineEvent::Started { url: url.into() }
    }

    fn location(url: &str) -> EngineEvent {
        EngineEvent::Location { url: url.into() }
    }

    fn failed(url: &str, error: LoadError) -> EngineEvent {
        EngineEvent::Failed { url: Some(url.into()), error, code: "CODE".into() }
    }

    fn status(status: u16) -> EngineEvent {
        EngineEvent::Response { status, address: None }
    }

    /// A page that has loaded `A` completely.
    fn showing_a() -> PageLoad {
        let mut page = PageLoad::default();
        page.request(A, 0);
        for event in [
            started(A),
            status(200),
            location(A),
            EngineEvent::Painted,
            EngineEvent::Ended { success: true },
        ] {
            page.handle(event, 100);
        }
        page
    }

    #[test]
    fn a_page_loads() {
        let mut page = PageLoad::default();
        assert!(page.view(0).home);
        page.handle(started("about:blank"), 0);
        assert!(page.view(0).home, "the engine's empty page is not one of the user's");

        page.request(A, 1000);
        let view = page.handle(started(A), 1100);
        assert!(view.loading && view.ticking && !view.home);
        assert_eq!((view.url.as_str(), view.host.as_str()), (A, "a.example"));
        assert_eq!(page.handle(EngineEvent::Progress(40), 1200).progress, 40);
        assert_eq!(page.handle(EngineEvent::Progress(20), 1200).progress, 40);
        page.handle(status(200), 1200);
        page.handle(EngineEvent::Security { secure: true }, 1200);
        page.handle(location(A), 1200);
        page.handle(EngineEvent::Title(Some("A".into())), 1200);
        page.handle(EngineEvent::Painted, 1300);
        let view = page.handle(EngineEvent::Ended { success: true }, 1500);
        assert!(!view.loading && !view.ticking && view.secure);
        assert_eq!((view.error, view.http_error), (None, None));
        assert_eq!(view.title.as_deref(), Some("A"));
        assert_eq!(page.facts().painted_after, Some(300));
        assert_eq!(page.facts().ended_after, Some(500));
    }

    #[test]
    fn a_picture_after_the_end_counts() {
        let mut page = PageLoad::default();
        page.request(A, 0);
        for event in [started(A), location(A), EngineEvent::Ended { success: true }] {
            page.handle(event, 100);
        }
        assert_eq!(page.facts().painted_after, None);
        let view = page.handle(EngineEvent::Painted, 200);
        page.handle(EngineEvent::Painted, 300);
        assert_eq!(
            (view.loading, view.error, page.facts().painted_after),
            (false, None, Some(200))
        );
    }

    #[test]
    fn the_page_behind_an_error_keeps_its_facts() {
        let mut page = showing_a();
        page.handle(EngineEvent::Security { secure: true }, 100);
        for _ in 0..2 {
            page.request(B, 200);
            page.handle(started(B), 200);
            page.handle(failed(B, LoadError::UnknownHost), 300);
        }
        assert_eq!(page.facts().status, None);
        assert_eq!(page.dismiss_error().as_deref(), Some(A));
        let view = page.view(400);
        assert!(view.secure, "the page is as safe as it was");
        assert_eq!((view.url.as_str(), page.facts().status), (A, Some(200)));
    }

    #[test]
    fn errors_are_reported_whatever_comes_first() {
        let end = EngineEvent::Ended { success: false };
        for events in [
            [failed(A, LoadError::UnknownHost), end.clone()],
            [end, failed(A, LoadError::UnknownHost)],
        ] {
            let mut page = PageLoad::default();
            page.request(A, 0);
            page.handle(started(A), 0);
            for event in events {
                page.handle(event, 10);
            }
            let view = page.handle(EngineEvent::Tick, 5000);
            assert_eq!(view.error, Some(LoadError::UnknownHost));
            assert!(!view.loading && !view.ticking);
            assert_eq!(page.facts().engine_code.as_deref(), Some("CODE"));
        }
    }

    #[test]
    fn without_a_connection_the_reason_is_the_connection() {
        for (error, expected) in [
            (LoadError::UnknownHost, LoadError::Offline),
            (LoadError::Timeout, LoadError::Offline),
            (LoadError::BadCertificate, LoadError::BadCertificate),
        ] {
            let mut page = PageLoad::default();
            page.set_online(false);
            page.request(A, 0);
            assert_eq!(page.handle(failed(A, error), 10).error, Some(expected));
        }
    }

    #[test]
    fn a_silent_server_is_noticed_and_given_up() {
        let mut page = PageLoad::default();
        page.request(A, 0);
        page.handle(started(A), 500);
        assert!(!page.handle(EngineEvent::Tick, SLOW_AFTER - 1).slow);
        let view = page.handle(EngineEvent::Tick, SLOW_AFTER);
        assert!(view.slow && view.loading && !view.stop_engine);
        let view = page.handle(EngineEvent::Tick, GIVE_UP_AFTER);
        assert_eq!(view.error, Some(LoadError::Timeout));
        assert!(view.stop_engine && !view.slow);
        let view = page.handle(EngineEvent::Ended { success: false }, GIVE_UP_AFTER + 1);
        assert_eq!(view.error, Some(LoadError::Timeout));
        assert!(!view.stop_engine);
    }

    #[test]
    fn an_engine_that_never_begins_is_noticed_too() {
        let mut page = PageLoad::default();
        page.request(A, 0);
        assert!(page.handle(EngineEvent::Tick, SLOW_AFTER).slow);
        assert!(page.handle(EngineEvent::Tick, GIVE_UP_AFTER).stop_engine);
    }

    #[test]
    fn redirects_by_scripts_do_not_hide_a_long_wait() {
        let mut page = PageLoad::default();
        page.request(A, 0);
        page.handle(started(A), 0);
        page.handle(EngineEvent::Ended { success: true }, 9000);
        // The page was empty and led on, so the user has seen nothing yet.
        page.request(A, 0);
        page.handle(started(A), 0);
        page.handle(started(B), 9000);
        assert!(page.handle(EngineEvent::Tick, SLOW_AFTER).slow);
    }

    #[test]
    fn a_page_that_never_finishes_loses_its_bar_but_stays() {
        let mut page = PageLoad::default();
        page.request(A, 0);
        page.handle(started(A), 0);
        page.handle(location(A), 0);
        page.handle(EngineEvent::Painted, 1000);
        assert!(page.handle(EngineEvent::Tick, SLOW_AFTER).loading);
        let view = page.handle(EngineEvent::Tick, 1000 + SLOW_AFTER);
        assert!(!view.loading && !view.slow && !view.stop_engine);
        assert_eq!(view.error, None);
    }

    #[test]
    fn a_new_request_ignores_the_end_of_the_one_before() {
        let mut page = PageLoad::default();
        page.request(A, 0);
        page.handle(started(A), 0);
        page.request(B, 100);
        page.handle(EngineEvent::Ended { success: false }, 110);
        page.handle(started(B), 120);
        let view = page.handle(EngineEvent::Tick, 5000);
        assert!(view.loading);
        assert_eq!(view.url, B);
    }

    #[test]
    fn a_load_that_ends_without_a_word_is_an_error() {
        let mut page = PageLoad::default();
        page.request(A, 0);
        page.handle(started(A), 0);
        page.handle(EngineEvent::Ended { success: false }, 100);
        assert_eq!(page.handle(EngineEvent::Tick, 200).error, None);
        assert_eq!(page.handle(EngineEvent::Tick, 1200).error, Some(LoadError::Unknown));

        // With a page to go back to, such as after a link that only starts something.
        let mut page = showing_a();
        page.handle(started(B), 1000);
        page.handle(EngineEvent::Ended { success: false }, 1100);
        let view = page.handle(EngineEvent::Tick, 2200);
        assert_eq!((view.url.as_str(), view.error, view.loading), (A, None, false));
    }

    #[test]
    fn http_errors_are_named() {
        // With a page of the site's own, which is shown.
        let mut page = showing_a();
        for event in [
            started(B),
            status(404),
            location(B),
            EngineEvent::Painted,
            EngineEvent::Ended { success: true },
        ] {
            page.handle(event, 1000);
        }
        let view = page.view(1000);
        assert_eq!((view.error, view.http_error), (None, Some(404)));

        // Without one.
        for last in [EngineEvent::Ended { success: true }, failed(B, LoadError::Unknown)] {
            let mut page = PageLoad::default();
            page.request(B, 0);
            page.handle(started(B), 0);
            page.handle(status(503), 10);
            page.handle(last, 20);
            assert_eq!(page.handle(EngineEvent::Tick, 1100).error, Some(LoadError::Http));
            assert_eq!(page.facts().status, Some(503));
        }
    }

    #[test]
    fn stop_and_retry() {
        let mut page = PageLoad::default();
        page.request(A, 0);
        page.handle(started(A), 0);
        page.stop();
        assert_eq!(page.view(10).error, Some(LoadError::Stopped));
        page.handle(EngineEvent::Ended { success: false }, 20);
        page.handle(failed(A, LoadError::ConnectionLost), 20);
        assert_eq!(page.view(20).error, Some(LoadError::Stopped));

        page.request(A, 1000);
        assert!(page.view(1000).loading);
        page.handle(started(A), 1000);
        page.handle(EngineEvent::Painted, 1100);
        page.stop();
        assert_eq!((page.view(1200).error, page.view(1200).loading), (None, false));
    }

    #[test]
    fn an_error_can_be_taken_away_from_the_page_behind_it() {
        let mut page = showing_a();
        assert!(!page.covers_a_page());
        page.request(B, 200);
        page.handle(failed(B, LoadError::UnknownHost), 300);
        assert_eq!(page.view(300).url, B);
        assert!(page.covers_a_page());
        assert_eq!(page.dismiss_error().as_deref(), Some(A));
        assert_eq!((page.view(300).url.as_str(), page.view(300).error), (A, None));

        let mut page = PageLoad::default();
        page.request(A, 0);
        page.handle(failed(A, LoadError::UnknownHost), 10);
        assert_eq!(page.dismiss_error(), None, "there was no page before");
    }

    #[test]
    fn refused_pages_say_so_whatever_the_engine_reports_later() {
        let mut page = showing_a();
        let refused = EngineEvent::Refused { url: B.into(), error: LoadError::Blocked };
        assert_eq!(page.handle(refused, 200).error, Some(LoadError::Blocked));
        page.handle(started(B), 210);
        page.handle(EngineEvent::Ended { success: false }, 220);
        let view = page.handle(EngineEvent::Tick, 5000);
        assert_eq!((view.error, view.url.as_str()), (Some(LoadError::Blocked), B));
        page.request(B, 6000);
        page.handle(started(B), 6000);
        assert!(page.view(6000).loading, "the rules may have changed");
    }

    #[test]
    fn documents_of_the_app_stand_for_a_page() {
        let mut page = PageLoad::default();
        page.show(A);
        page.handle(started("file:///data/reader.html"), 10);
        page.handle(location("file:///data/reader.html"), 10);
        let view = page.handle(EngineEvent::Ended { success: true }, 20);
        assert_eq!((view.url.as_str(), view.loading, view.home), (A, false, false));
        assert!(page.handle(started(B), 30).loading);
    }

    #[test]
    fn crashes_are_shown_until_a_new_load() {
        for (event, error) in [
            (EngineEvent::Crashed, LoadError::PageCrashed),
            (EngineEvent::Killed, LoadError::PageKilled),
        ] {
            let mut page = showing_a();
            assert_eq!(page.handle(event, 200).error, Some(error));
            assert!(error.is_crash());
            page.request(A, 300);
            assert!(page.view(300).loading);
            page.handle(EngineEvent::Crashed, 400);
            assert!(!page.covers_a_page(), "there is no page to go back to");
        }
    }

    #[test]
    fn a_download_leaves_the_page_alone() {
        let mut page = showing_a();
        page.handle(started(B), 1000);
        let view = page.handle(EngineEvent::Download, 1100);
        assert_eq!((view.url.as_str(), view.loading, view.error), (A, false, None));
        let mut page = PageLoad::default();
        page.request(B, 0);
        assert!(page.handle(EngineEvent::Download, 10).home);
    }

    #[test]
    fn hosts_without_an_address_are_shown_as_typed() {
        assert_eq!(host_of("https://user@bücher.example:8080/a?b"), "xn--bcher-kva.example");
        assert_eq!(host_of("about:crashcontent"), "about:crashcontent");
        assert_eq!(host_of("data:text/html,x?secret"), "data:text/html,x");
    }

    #[test]
    fn a_page_that_the_user_keeps_is_shown_as_before() {
        let mut page = showing_a();
        page.handle(EngineEvent::Security { secure: true }, 100);
        let before = page.view(100);
        // Another address, and the same one again.
        for url in [B, A] {
            page.request(url, 200);
            assert!(page.view(200).loading);
            assert_eq!(page.handle(EngineEvent::Kept, 300), before);
        }
        assert_eq!(page.handle(EngineEvent::Kept, 400), before);
    }
}
