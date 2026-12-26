//! The engine, which runs in Kotlin: what it is asked for, and what it tells.
//!
//! Commands with an answer carry the number of a request. The app gives the answer to
//! [`Pending`] through `Browser.engine_replied`.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use browser_core::{TabId, Url};
use browser_engine::{
    self as engine, EngineCommand, EngineError, EngineEvent, EngineHandle, Reply,
};
use browser_net::{BlockReason, Decision, RequestInfo, ResourceKind, file_name};

use crate::types::{
    ConsoleLevel, CookieBlocking, DateKind, DohMode, LoadError, PageEvent, Permission, SelectOption,
};

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct PageOptions {
    /// Keep everything in memory, apart from the normal pages.
    pub private: bool,
    /// 1.0 is the normal size.
    pub zoom: f32,
    /// Ask for the pages made for computers.
    pub desktop: bool,
    /// Take the place of the current page in the history.
    pub replace: bool,
}

/// What applies to all pages.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct EngineSettings {
    pub doh_mode: DohMode,
    pub doh_endpoint: String,
    pub global_privacy_control: bool,
    /// What pages are told that ask for a dark or light system. `None` to follow the phone.
    pub dark: Option<bool>,
    /// Report what pages write to their console.
    pub console: bool,
    /// Give pages less exact answers about this device, except on these sites.
    pub block_fingerprinting: bool,
    pub exact_sites: Vec<String>,
    /// Let the page that plays something go on in the background.
    pub background_playback: bool,
    pub cookies: CookieBlocking,
    /// Refuse windows that open although nobody tapped anything.
    pub block_popups: bool,
    /// Let the user zoom where the page forbids it.
    pub force_zoom: bool,
    /// Allow players to use the phone's component for encrypted videos.
    pub protected_media: bool,
    pub pages: PageRules,
}

/// How pages are changed before their own scripts run. See `PageRules` in
/// `browser-engine`.
#[derive(Clone, Debug, Default, PartialEq, uniffi::Record)]
pub struct PageRules {
    pub uncloak: bool,
    pub scriptless: Vec<String>,
    pub all_scriptless: bool,
    pub scripted: Vec<String>,
    pub youtube_ads: Vec<String>,
    pub youtube_shorts: Vec<String>,
    pub youtube_promoted: Vec<String>,
    pub youtube_members: Vec<String>,
}

impl From<engine::PageRules> for PageRules {
    fn from(rules: engine::PageRules) -> Self {
        let engine::PageRules {
            uncloak,
            scriptless,
            all_scriptless,
            scripted,
            youtube_ads,
            youtube_shorts,
            youtube_promoted,
            youtube_members,
        } = rules;
        Self {
            uncloak,
            scriptless,
            all_scriptless,
            scripted,
            youtube_ads,
            youtube_shorts,
            youtube_promoted,
            youtube_members,
        }
    }
}

/// What the engine has to do. See `EngineCommand` for the details.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum EngineCall {
    Configure { settings: EngineSettings },
    SetVisible { visible: bool },
    Load { tab: u64, url: String, options: PageOptions, state: Option<String> },
    Reload { tab: u64 },
    Stop { tab: u64 },
    GoBack { tab: u64 },
    GoForward { tab: u64 },
    GoTo { tab: u64, index: u32 },
    ActivateTab { tab: Option<u64> },
    CloseTab { tab: u64 },
    AnswerPrompt { id: u64, answer: EngineAnswer },
    SetZoom { tab: u64, zoom: f32 },
    SetDesktopMode { tab: u64, enabled: bool },
    Find { text: String },
    FindNext { forward: bool },
    ReadPage { request: u64 },
    ShowReader { tab: u64, html: String },
    ShowSaved { tab: u64, url: String, options: PageOptions, html: String },
    Thumbnail { request: u64, max_width: u32 },
    Cookies { request: u64, url: String, private: bool },
    SaveBody { request: u64, body: u64, path: String },
    DropBody { body: u64 },
    ClearBrowsingData { request: u64, sites: bool, cache: bool },
    ClearSite { request: u64, host: String },
    ClearPrivateData,
}

#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum EngineAnswer {
    Dismiss,
    Accept,
    Text { text: String },
    Options { ids: Vec<u32> },
    Files { uris: Vec<String> },
    Allow { allow: bool },
    SignIn { user: String, password: String },
}

impl From<engine::PromptAnswer> for EngineAnswer {
    fn from(answer: engine::PromptAnswer) -> Self {
        use engine::PromptAnswer as Answer;
        match answer {
            Answer::Dismiss => Self::Dismiss,
            Answer::Accept => Self::Accept,
            Answer::Text(text) => Self::Text { text },
            Answer::Options(ids) => Self::Options { ids },
            Answer::Files(uris) => Self::Files { uris },
            Answer::Allow(allow) => Self::Allow { allow },
            Answer::SignIn { user, password } => Self::SignIn { user, password },
        }
    }
}

/// The answer to a call with a request number.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum EngineReply {
    Done,
    Text { text: String },
    Bytes { bytes: Vec<u8> },
    Size { size: u64 },
    Failed { reason: String },
}

#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum EnginePrompt {
    Alert { message: String },
    Confirm { message: String },
    Input { message: String, default_text: String },
    Select { options: Vec<SelectOption>, selected: Vec<u32>, multiple: bool },
    File { types: Vec<String>, multiple: bool, capture: bool },
    Date { kind: DateKind, default_text: String },
    Color { default_text: String },
    LeavePage,
    Permission { permission: Permission },
    ContextMenu { link: Option<String>, image: Option<String> },
    SignIn { host: String, again: bool },
}

impl From<EnginePrompt> for engine::Prompt {
    fn from(prompt: EnginePrompt) -> Self {
        let address = |text: Option<String>| text.and_then(|text| Url::parse(&text).ok());
        match prompt {
            EnginePrompt::Alert { message } => Self::Alert { message },
            EnginePrompt::Confirm { message } => Self::Confirm { message },
            EnginePrompt::Input { message, default_text } => {
                Self::Input { message, default: default_text }
            }
            EnginePrompt::Select { options, selected, multiple } => {
                let options = options.into_iter().map(|option| engine::SelectOption {
                    id: option.id,
                    label: option.label,
                    group: option.group,
                    disabled: option.disabled,
                });
                Self::Select { options: options.collect(), selected, multiple }
            }
            EnginePrompt::File { types, multiple, capture } => {
                Self::File { types, multiple, capture }
            }
            EnginePrompt::Date { kind, default_text } => {
                Self::Date { kind: kind.into(), default: default_text }
            }
            EnginePrompt::Color { default_text } => Self::Color { default: default_text },
            EnginePrompt::LeavePage => Self::LeavePage,
            EnginePrompt::Permission { permission } => Self::Permission(permission.into()),
            EnginePrompt::ContextMenu { link, image } => {
                Self::ContextMenu { link: address(link), image: address(image) }
            }
            EnginePrompt::SignIn { host, again } => Self::SignIn { host, again },
        }
    }
}

/// What the engine tells. See `EngineEvent` in `browser-engine` for the details.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum EngineNews {
    Page {
        tab: u64,
        event: PageEvent,
    },
    HistoryChanged {
        tab: u64,
        urls: Vec<String>,
        current: u32,
        title: Option<String>,
        state: Option<String>,
    },
    Visited {
        tab: u64,
        url: String,
    },
    PopupOpened {
        tab: u64,
        opener: u64,
        url: Option<String>,
    },
    CloseRequested {
        tab: u64,
    },
    Console {
        tab: u64,
        level: ConsoleLevel,
        message: String,
    },
    Prompt {
        tab: u64,
        id: u64,
        prompt: EnginePrompt,
    },
    PromptDismissed {
        id: u64,
    },
    ForeignLink {
        tab: u64,
        url: String,
        /// Whether the user has just touched something that may lead there.
        is_wanted: bool,
    },
    Download {
        tab: u64,
        url: String,
        /// The header `Content-Disposition`, which may hold a name.
        disposition: Option<String>,
        mime: Option<String>,
        total: Option<u64>,
        tag: Option<String>,
        /// `None` if the engine has only the head of the answer.
        body: Option<u64>,
    },
    Received {
        body: u64,
        bytes: u64,
    },
    FindResult {
        tab: u64,
        current: u32,
        total: u32,
    },
    Failed {
        reason: String,
    },
}

impl EngineNews {
    /// `None` if it holds an address that is none.
    pub(crate) fn into_event(self) -> Option<EngineEvent> {
        Some(match self {
            Self::Page { tab, event } => EngineEvent::Page { tab: TabId(tab), event },
            Self::HistoryChanged { tab, urls, current, title, state } => {
                // The position only fits a complete list.
                let urls = urls.iter().map(|url| Url::parse(url).ok()).collect::<Option<_>>()?;
                let current = usize::try_from(current).ok()?;
                let title = title.filter(|title| !title.is_empty());
                EngineEvent::HistoryChanged { tab: TabId(tab), urls, current, title, state }
            }
            Self::Visited { tab, url } => {
                EngineEvent::Visited { tab: TabId(tab), url: Url::parse(&url).ok()? }
            }
            Self::PopupOpened { tab, opener, url } => EngineEvent::PopupOpened {
                tab: TabId(tab),
                opener: TabId(opener),
                url: url.and_then(|url| Url::parse(&url).ok()),
            },
            Self::CloseRequested { tab } => EngineEvent::CloseRequested { tab: TabId(tab) },
            Self::Console { tab, level, message } => {
                EngineEvent::Console { tab: TabId(tab), level: level.into(), message }
            }
            Self::Prompt { tab, id, prompt } => {
                EngineEvent::Prompt { tab: TabId(tab), id, prompt: prompt.into() }
            }
            Self::PromptDismissed { id } => EngineEvent::PromptDismissed { id },
            Self::ForeignLink { tab, url, is_wanted } => {
                EngineEvent::ForeignLink { tab: TabId(tab), url: Url::parse(&url).ok()?, is_wanted }
            }
            Self::Download { tab, url, disposition, mime, total, tag, body } => {
                let url = Url::parse(&url).ok()?;
                EngineEvent::DownloadRequested {
                    tab: TabId(tab),
                    file_name: file_name(disposition.as_deref(), &url, mime.as_deref()),
                    url,
                    mime,
                    total,
                    tag,
                    body,
                }
            }
            Self::Received { body, bytes } => EngineEvent::Received { body, bytes },
            Self::FindResult { tab, current, total } => {
                EngineEvent::FindResult { tab: TabId(tab), current, total }
            }
            Self::Failed { reason } => EngineEvent::Failed { reason },
        })
    }
}

/// Implemented in Kotlin. Called on a background thread; must not block, and has to
/// carry out the calls in their order.
#[uniffi::export(with_foreign)]
pub trait EnginePort: Send + Sync {
    fn execute(&self, call: EngineCall);
}

/// The answers that the engine still owes.
#[derive(Default)]
pub(crate) struct Pending {
    next: AtomicU64,
    waiting: Mutex<HashMap<u64, Waiting>>,
}

enum Waiting {
    Done(Reply<()>),
    Text(Reply<String>),
    MaybeText(Reply<Option<String>>),
    Bytes(Reply<Vec<u8>>),
    Size(Reply<u64>),
}

impl Pending {
    fn add(&self, waiting: Waiting) -> u64 {
        let request = self.next.fetch_add(1, Ordering::Relaxed);
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner).insert(request, waiting);
        request
    }

    pub fn answer(&self, request: u64, reply: EngineReply) {
        let found = self.waiting.lock().unwrap_or_else(PoisonError::into_inner).remove(&request);
        let failed = |reply: EngineReply| {
            EngineError::Refused(match reply {
                EngineReply::Failed { reason } => reason,
                _ => "the engine gave another kind of answer".to_owned(),
            })
        };
        match (found, reply) {
            (Some(Waiting::Done(to)), EngineReply::Done) => to(Ok(())),
            (Some(Waiting::Text(to)), EngineReply::Text { text }) => to(Ok(text)),
            (Some(Waiting::MaybeText(to)), EngineReply::Text { text }) => to(Ok(Some(text))),
            (Some(Waiting::MaybeText(to)), EngineReply::Done) => to(Ok(None)),
            (Some(Waiting::Bytes(to)), EngineReply::Bytes { bytes }) => to(Ok(bytes)),
            (Some(Waiting::Size(to)), EngineReply::Size { size }) => to(Ok(size)),
            (Some(Waiting::Done(to)), other) => to(Err(failed(other))),
            (Some(Waiting::Text(to)), other) => to(Err(failed(other))),
            (Some(Waiting::MaybeText(to)), other) => to(Err(failed(other))),
            (Some(Waiting::Bytes(to)), other) => to(Err(failed(other))),
            (Some(Waiting::Size(to)), other) => to(Err(failed(other))),
            (None, _) => tracing::debug!(request, "an answer that nobody waits for"),
        }
    }
}

/// Lets the rest of the browser use the engine behind a port.
pub(crate) fn connect(port: Arc<dyn EnginePort>, pending: Arc<Pending>) -> EngineHandle {
    EngineHandle::new(move |command| {
        let call = to_call(command, &pending);
        // UniFFI turns an exception thrown by Kotlin into a panic.
        crate::guard::contain("engine", || port.execute(call)).ok_or(EngineError::Stopped)
    })
}

fn to_call(command: EngineCommand, pending: &Pending) -> EngineCall {
    use EngineCommand as Command;
    match command {
        Command::Configure(settings) => EngineCall::Configure {
            settings: EngineSettings {
                doh_mode: settings.doh.into(),
                doh_endpoint: settings.doh_endpoint,
                global_privacy_control: settings.global_privacy_control,
                dark: settings.dark,
                console: settings.console,
                block_fingerprinting: settings.block_fingerprinting,
                exact_sites: settings.exact_sites,
                background_playback: settings.background_playback,
                cookies: settings.cookies.into(),
                block_popups: settings.block_popups,
                force_zoom: settings.force_zoom,
                protected_media: settings.protected_media,
                pages: settings.pages.into(),
            },
        },
        Command::SetVisible(visible) => EngineCall::SetVisible { visible },
        Command::Load { tab, url, options, state } => {
            EngineCall::Load { tab: tab.0, url: url.into(), options: options.into(), state }
        }
        Command::Reload(tab) => EngineCall::Reload { tab: tab.0 },
        Command::Stop(tab) => EngineCall::Stop { tab: tab.0 },
        Command::GoBack(tab) => EngineCall::GoBack { tab: tab.0 },
        Command::GoForward(tab) => EngineCall::GoForward { tab: tab.0 },
        Command::GoTo { tab, index } => EngineCall::GoTo { tab: tab.0, index },
        Command::ActivateTab(tab) => EngineCall::ActivateTab { tab: tab.map(|tab| tab.0) },
        Command::CloseTab(tab) => EngineCall::CloseTab { tab: tab.0 },
        Command::AnswerPrompt { id, answer } => {
            EngineCall::AnswerPrompt { id, answer: answer.into() }
        }
        Command::SetZoom { tab, zoom } => EngineCall::SetZoom { tab: tab.0, zoom },
        Command::SetDesktopMode { tab, enabled } => {
            EngineCall::SetDesktopMode { tab: tab.0, enabled }
        }
        Command::Find(text) => EngineCall::Find { text },
        Command::FindNext { forward } => EngineCall::FindNext { forward },
        Command::ReadPage { reply } => {
            EngineCall::ReadPage { request: pending.add(Waiting::Text(reply)) }
        }
        Command::ShowReader { tab, html } => EngineCall::ShowReader { tab: tab.0, html },
        Command::ShowSaved { tab, url, options, html } => {
            EngineCall::ShowSaved { tab: tab.0, url: url.into(), options: options.into(), html }
        }
        Command::Thumbnail { max_width, reply } => {
            EngineCall::Thumbnail { request: pending.add(Waiting::Bytes(reply)), max_width }
        }
        Command::Cookies { url, private, reply } => EngineCall::Cookies {
            request: pending.add(Waiting::MaybeText(reply)),
            url: url.into(),
            private,
        },
        Command::SaveBody { body, path, reply } => {
            EngineCall::SaveBody { request: pending.add(Waiting::Size(reply)), body, path }
        }
        Command::DropBody(body) => EngineCall::DropBody { body },
        Command::ClearBrowsingData { sites, cache, reply } => EngineCall::ClearBrowsingData {
            request: pending.add(Waiting::Done(reply)),
            sites,
            cache,
        },
        Command::ClearSite { host, reply } => {
            EngineCall::ClearSite { request: pending.add(Waiting::Done(reply)), host }
        }
        Command::ClearPrivateData => EngineCall::ClearPrivateData,
    }
}

impl From<engine::PageOptions> for PageOptions {
    fn from(options: engine::PageOptions) -> Self {
        let engine::PageOptions { private, zoom, desktop, replace } = options;
        Self { private, zoom, desktop, replace }
    }
}

/// A request that a page is about to make.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct PageRequest {
    pub tab: Option<u64>,
    pub url: String,
    pub method: String,
    /// The name that the WebExtensions API has for it, such as `main_frame`.
    pub kind: String,
    /// The document that caused the request.
    pub initiator: Option<String>,
    /// The page shown in the tab.
    pub page: Option<String>,
    /// The name behind the name of the host, if it was looked up.
    pub canonical: Option<String>,
    pub private: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, uniffi::Enum)]
pub enum Verdict {
    Allow,
    Block,
    Redirect { url: String },
}

/// What the browser adds to a page.
#[derive(Clone, Debug, Default, PartialEq, uniffi::Record)]
pub struct PageAdditions {
    pub styles: Vec<String>,
    pub scripts: Vec<String>,
    /// Rules for the script in the page, each as JSON.
    pub procedures: Vec<String>,
}

/// What the user touched right before a page did something.
#[derive(Clone, Debug, uniffi::Record)]
pub struct PageTap {
    /// The address of the link, if it was one.
    pub link: Option<String>,
    /// Whether it looks like a button.
    pub on_control: bool,
    /// Whether it has opened a window already.
    pub is_used: bool,
}

impl From<PageTap> for browser_net::Tap {
    fn from(tap: PageTap) -> Self {
        Self {
            link: tap.link.and_then(|link| Url::parse(&link).ok()),
            on_control: tap.on_control,
            is_used: tap.is_used,
        }
    }
}

impl PageRequest {
    /// `None` for addresses that nothing can be said about.
    pub(crate) fn info(&self) -> Option<RequestInfo> {
        let address = |text: &Option<String>| text.as_deref().and_then(|it| Url::parse(it).ok());
        let kind = match self.kind.as_str() {
            "main_frame" => ResourceKind::Document,
            "sub_frame" | "object" => ResourceKind::Frame,
            "script" => ResourceKind::Script,
            "stylesheet" | "xslt" => ResourceKind::Style,
            "image" | "imageset" => ResourceKind::Image,
            "font" => ResourceKind::Font,
            "media" => ResourceKind::Media,
            "xmlhttprequest" | "websocket" => ResourceKind::Fetch,
            "beacon" | "ping" => ResourceKind::Ping,
            _ => ResourceKind::Other,
        };
        Some(RequestInfo {
            url: Url::parse(&self.url).ok()?,
            method: self.method.clone(),
            kind,
            initiator: address(&self.initiator),
            page: address(&self.page).filter(|_| kind != ResourceKind::Document),
            canonical: self.canonical.clone(),
            is_redirect: false,
            private: self.private,
        })
    }
}

/// What the engine can do about a decision, and why it is not simply allowed.
pub(crate) fn carry_out(
    decision: Decision,
    request: &RequestInfo,
) -> (Verdict, Option<BlockReason>) {
    let shows_document = matches!(request.kind, ResourceKind::Document | ResourceKind::Frame);
    match decision {
        Decision::Allow => (Verdict::Allow, None),
        Decision::Clean(target) => (Verdict::Redirect { url: target.into() }, None),
        // Resending a form is not worth the risk of doing it insecurely.
        Decision::Upgrade(target) if !shows_document || request.method == "GET" => {
            (Verdict::Redirect { url: target.into() }, None)
        }
        Decision::Upgrade(_) => (Verdict::Block, Some(BlockReason::Insecure)),
        Decision::Block(reason) => (Verdict::Block, Some(reason)),
        Decision::Substitute(url, reason) => (Verdict::Redirect { url }, Some(reason)),
    }
}

/// The error page for a page that was not even requested.
pub(crate) fn refusal(reason: &BlockReason) -> LoadError {
    match reason {
        BlockReason::Insecure => LoadError::Insecure,
        _ => LoadError::Blocked,
    }
}

#[cfg(test)]
#[expect(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn answers_reach_whoever_asked() {
        let pending = Pending::default();
        let (sender, receiver) = std::sync::mpsc::channel();
        let ask = |pending: &Pending| {
            let sender = sender.clone();
            pending.add(Waiting::Text(Box::new(move |answer| drop(sender.send(answer)))))
        };
        let (first, second, third) = (ask(&pending), ask(&pending), ask(&pending));
        pending.answer(second, EngineReply::Text { text: "b".into() });
        pending.answer(second, EngineReply::Text { text: "again".into() });
        assert_eq!(receiver.try_recv(), Ok(Ok("b".into())));
        pending.answer(first, EngineReply::Failed { reason: "too large".into() });
        assert_eq!(receiver.try_recv(), Ok(Err(EngineError::Refused("too large".into()))));
        pending.answer(third, EngineReply::Done);
        assert!(receiver.try_recv().is_ok_and(|answer| answer.is_err()));
        assert!(receiver.try_recv().is_err());
    }

    #[test]
    fn a_broken_port_is_an_error_and_no_panic() {
        struct Broken;
        impl EnginePort for Broken {
            #[expect(clippy::panic)]
            fn execute(&self, _: EngineCall) {
                panic!("like an exception thrown by Kotlin");
            }
        }
        let engine = connect(Arc::new(Broken), Arc::default());
        assert_eq!(engine.send(EngineCommand::ClearPrivateData), Err(EngineError::Stopped));
    }

    #[test]
    fn forms_are_not_sent_a_second_time() {
        let request = |kind: &str, method: &str| PageRequest {
            tab: None,
            url: "http://a.test/".into(),
            method: method.into(),
            kind: kind.into(),
            initiator: None,
            page: None,
            canonical: None,
            private: false,
        };
        let verdict = |request: PageRequest| {
            let info = request.info().unwrap();
            let target = Url::parse("https://a.test/").unwrap();
            carry_out(Decision::Upgrade(target), &info)
        };
        let upgraded = (Verdict::Redirect { url: "https://a.test/".into() }, None);
        assert_eq!(verdict(request("main_frame", "GET")), upgraded);
        assert_eq!(verdict(request("image", "GET")), upgraded);
        let refused = (Verdict::Block, Some(BlockReason::Insecure));
        assert_eq!(verdict(request("main_frame", "POST")), refused);
    }
}
