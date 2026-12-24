//! What Kotlin and Rust tell each other.

use browser_core as core;
use browser_engine as engine;
use browser_storage as storage;

#[derive(Debug, thiserror::Error, uniffi::Error)]
#[uniffi(flat_error)]
pub enum BrowserError {
    #[error("the browser could not be started: {0}")]
    Start(String),
    /// The message is meant for the user.
    #[error("{0}")]
    Invalid(String),
    #[error("could not read or write the data: {0}")]
    Storage(String),
    #[error("{0}")]
    Network(String),
}

impl BrowserError {
    pub(crate) fn start(error: impl ToString) -> Self {
        Self::Start(error.to_string())
    }
}

impl From<storage::StorageError> for BrowserError {
    fn from(error: storage::StorageError) -> Self {
        Self::Storage(error.to_string())
    }
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct BrowserOptions {
    /// Private directory for the configuration, session and site data.
    pub data_dir: String,
    /// How long ago Android started the app, to measure the whole start.
    pub millis_since_launch: u32,
}

/// Mirrors an enum of another crate, which UniFFI cannot export.
macro_rules! mirror {
    ($(#[$meta:meta])* $name:ident <=> $other:path { $($variant:ident),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, Eq, PartialEq, uniffi::Enum)]
        pub enum $name { $($variant),+ }

        impl From<$other> for $name {
            fn from(value: $other) -> Self {
                use $other as Other;
                match value { $(Other::$variant => Self::$variant),+ }
            }
        }

        impl From<$name> for $other {
            fn from(value: $name) -> Self {
                match value { $($name::$variant => Self::$variant),+ }
            }
        }
    };
}

mirror!(Security <=> core::Security {
    None, Insecure, Secure, CertificateError, CertificateBypassed
});
mirror!(DohMode <=> core::DohMode { Off, Opportunistic, Strict });
mirror!(ToolbarPosition <=> core::ToolbarPosition { Top, Bottom });
mirror!(Theme <=> core::Theme { System, Light, Dark, Amoled });
mirror!(Permission <=> engine::Permission { Geolocation, Camera, Microphone, Clipboard });
mirror!(MenuAction <=> engine::MenuAction { Cut, Copy, SelectAll });
mirror!(DownloadState <=> core::DownloadState {
    Queued, Running, Paused, Failed, Finished, Saved
});
mirror!(SuggestionKind <=> storage::SuggestionKind { Bookmark, History });
mirror!(Touch <=> engine::TouchPhase { Down, Move, Up, Cancel });
mirror!(Key <=> engine::EditKey { Backspace, Delete, Enter, Tab, Left, Right, Up, Down });
mirror!(AccessibleRole <=> engine::AccessibleRole {
    Text, Heading, Link, Button, CheckBox, RadioButton, TextField, ComboBox, Image
});

impl Permission {
    const ALL: [Self; 4] = [Self::Geolocation, Self::Camera, Self::Microphone, Self::Clipboard];

    /// How the choice is stored; must never change.
    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::Geolocation => "geolocation",
            Self::Camera => "camera",
            Self::Microphone => "microphone",
            Self::Clipboard => "clipboard",
        }
    }

    pub(crate) fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|permission| permission.key() == key)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, uniffi::Enum)]
pub enum LoadState {
    Blank,
    Loading,
    Interactive,
    Complete,
    Crashed,
}

impl From<core::TabState> for LoadState {
    fn from(state: core::TabState) -> Self {
        match state {
            // Closed tabs are removed before anything can look at them.
            core::TabState::Blank | core::TabState::Closed => Self::Blank,
            core::TabState::Loading => Self::Loading,
            core::TabState::Interactive => Self::Interactive,
            core::TabState::Complete => Self::Complete,
            core::TabState::Crashed => Self::Crashed,
        }
    }
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct TabInfo {
    pub id: u64,
    /// `None` for a new tab.
    pub url: Option<String>,
    pub title: Option<String>,
    pub state: LoadState,
    /// From 0 to 100.
    pub progress: u8,
    pub can_go_back: bool,
    pub can_go_forward: bool,
    pub private: bool,
    pub desktop_mode: bool,
    pub zoom_percent: u32,
    /// Whether ads and trackers are blocked on this site.
    pub shield_enabled: bool,
    pub blocked_on_page: u32,
    pub security: Security,
    pub reader_active: bool,
    pub bookmarked: bool,
}

/// A tab as the tab switcher shows it.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct TabSummary {
    pub id: u64,
    pub title: Option<String>,
    pub url: Option<String>,
    pub private: bool,
    pub hibernated: bool,
    /// Goes up with every new thumbnail; 0 means there is none.
    pub thumbnail_version: u32,
}

impl From<&core::Tab> for TabSummary {
    fn from(tab: &core::Tab) -> Self {
        Self {
            id: tab.id().0,
            title: tab.title().map(str::to_owned),
            url: tab.url().map(ToString::to_string),
            private: tab.is_private(),
            hibernated: tab.is_hibernated(),
            thumbnail_version: tab.details().thumbnail_version,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct FindState {
    /// Counts from 1; 0 if nothing was found.
    pub current: u32,
    pub total: u32,
}

/// Everything the UI draws. Always complete, so a missed update is harmless.
#[derive(Clone, Debug, Default, PartialEq, uniffi::Record)]
pub struct BrowserState {
    pub active_tab: Option<TabInfo>,
    pub tabs: Vec<TabSummary>,
    pub can_undo_close: bool,
    /// Requests stopped since launch.
    pub blocked_requests: u64,
    /// Set while a search in the page is under way and has a result.
    pub find: Option<FindState>,
}

/// Something the user has to answer, with `Browser.answer_prompt`.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Prompt {
    pub id: u64,
    /// The site that asks.
    pub host: Option<String>,
    pub private: bool,
    pub kind: PromptKind,
}

#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum PromptKind {
    Alert {
        message: String,
    },
    Confirm {
        message: String,
    },
    Input {
        message: String,
        default_text: String,
    },
    Select {
        options: Vec<SelectOption>,
        selected: Vec<u32>,
        multiple: bool,
    },
    File {
        /// Without the dot. Empty if every file is welcome.
        extensions: Vec<String>,
        multiple: bool,
    },
    Permission {
        permission: Permission,
    },
    /// The app offers more than `MenuAction` with its other functions, and then answers
    /// with `Dismiss`.
    ContextMenu {
        link: Option<String>,
        image: Option<String>,
        can_cut: bool,
        can_copy: bool,
        can_paste: bool,
        can_select_all: bool,
    },
    SignIn {
        server: String,
    },
    /// A link for another app. `Accept` means that the app opens it itself.
    ExternalLink {
        url: String,
        scheme: String,
        /// What to show the user: a phone number, for example.
        target: String,
        /// Page to open if no app can handle the link.
        fallback: Option<String>,
    },
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct SelectOption {
    pub id: u32,
    pub label: String,
    pub group: Option<String>,
    pub disabled: bool,
}

impl From<engine::Prompt> for PromptKind {
    fn from(prompt: engine::Prompt) -> Self {
        use engine::Prompt;
        match prompt {
            Prompt::Alert { message } => Self::Alert { message },
            Prompt::Confirm { message } => Self::Confirm { message },
            Prompt::Input { message, default } => Self::Input { message, default_text: default },
            Prompt::Select { options, selected, multiple } => Self::Select {
                options: options
                    .into_iter()
                    .map(|option| SelectOption {
                        id: option.id,
                        label: option.label,
                        group: option.group,
                        disabled: option.disabled,
                    })
                    .collect(),
                selected,
                multiple,
            },
            Prompt::File { extensions, multiple } => Self::File { extensions, multiple },
            Prompt::Permission(permission) => Self::Permission { permission: permission.into() },
            Prompt::ContextMenu { link, image, can_cut, can_copy, can_paste, can_select_all } => {
                Self::ContextMenu {
                    link: link.map(String::from),
                    image: image.map(String::from),
                    can_cut,
                    can_copy,
                    can_paste,
                    can_select_all,
                }
            }
            Prompt::SignIn { host } => Self::SignIn { server: host },
        }
    }
}

/// An answer that does not fit the prompt counts as `Dismiss`.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum PromptAnswer {
    Dismiss,
    Accept,
    Text { text: String },
    Options { ids: Vec<u32> },
    Files { paths: Vec<String> },
    Permission { allow: bool, remember: bool },
    Menu { action: MenuAction },
    SignIn { user: String, password: String },
}

impl From<PromptAnswer> for engine::PromptAnswer {
    fn from(answer: PromptAnswer) -> Self {
        match answer {
            PromptAnswer::Dismiss => Self::Dismiss,
            PromptAnswer::Accept => Self::Accept,
            PromptAnswer::Text { text } => Self::Text(text),
            PromptAnswer::Options { ids } => Self::Options(ids),
            PromptAnswer::Files { paths } => {
                Self::Files(paths.into_iter().map(Into::into).collect())
            }
            PromptAnswer::Permission { allow, .. } => Self::Allow(allow),
            PromptAnswer::Menu { action } => Self::Menu(action.into()),
            PromptAnswer::SignIn { user, password } => Self::SignIn { user, password },
        }
    }
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Settings {
    pub homepage: String,
    pub search_name: String,
    /// URL with `{query}` where the search terms go.
    pub search_template: String,
    pub https_only: bool,
    /// Takes effect when the app is started again.
    pub global_privacy_control: bool,
    pub block_ads: bool,
    pub restore_session: bool,
    pub save_history: bool,
    pub doh_mode: DohMode,
    pub doh_endpoint: String,
    pub toolbar_position: ToolbarPosition,
    pub theme: Theme,
    pub max_live_tabs: u32,
}

impl From<&core::BrowserConfig> for Settings {
    fn from(config: &core::BrowserConfig) -> Self {
        Self {
            homepage: config.homepage.clone(),
            search_name: config.search_engine.name.clone(),
            search_template: config.search_engine.template.clone(),
            https_only: config.https_only,
            global_privacy_control: config.global_privacy_control,
            block_ads: config.block_ads,
            restore_session: config.restore_session,
            save_history: config.save_history,
            doh_mode: config.doh_mode.into(),
            doh_endpoint: config.doh_endpoint.clone(),
            toolbar_position: config.toolbar_position.into(),
            theme: config.theme.into(),
            max_live_tabs: config.max_live_tabs,
        }
    }
}

impl Settings {
    /// Keeps what the settings do not show.
    pub(crate) fn apply_to(self, config: &core::BrowserConfig) -> core::BrowserConfig {
        core::BrowserConfig {
            homepage: self.homepage,
            search_engine: core::SearchEngine {
                name: self.search_name,
                template: self.search_template,
            },
            https_only: self.https_only,
            global_privacy_control: self.global_privacy_control,
            block_ads: self.block_ads,
            restore_session: self.restore_session,
            save_history: self.save_history,
            doh_mode: self.doh_mode.into(),
            doh_endpoint: self.doh_endpoint,
            toolbar_position: self.toolbar_position.into(),
            theme: self.theme.into(),
            max_live_tabs: self.max_live_tabs,
            ..config.clone()
        }
    }
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct DownloadInfo {
    pub id: u64,
    pub file_name: String,
    pub mime: Option<String>,
    pub host: String,
    pub received: u64,
    pub total: Option<u64>,
    pub state: DownloadState,
    pub error: Option<String>,
    /// Where the data is until it is saved.
    pub path: String,
    /// Android's address of the saved file.
    pub public_uri: Option<String>,
}

impl From<&core::Download> for DownloadInfo {
    fn from(download: &core::Download) -> Self {
        Self {
            id: download.id.0.unsigned_abs(),
            file_name: download.file_name.clone(),
            mime: download.mime.clone(),
            host: download.url.host_str().unwrap_or_default().to_owned(),
            received: download.received,
            total: download.total,
            state: download.state.into(),
            error: download.error.clone(),
            path: download.part_path.to_string_lossy().into_owned(),
            public_uri: download.public_uri.clone(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Suggestion {
    pub title: Option<String>,
    pub url: String,
    pub kind: SuggestionKind,
}

impl From<storage::Suggestion> for Suggestion {
    fn from(suggestion: storage::Suggestion) -> Self {
        Self { title: suggestion.title, url: suggestion.url, kind: suggestion.kind.into() }
    }
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Bookmark {
    pub id: i64,
    /// The folder it is in; `None` at the top level.
    pub parent: Option<i64>,
    pub title: String,
    /// `None` for a folder.
    pub url: Option<String>,
    pub tags: Vec<String>,
}

impl From<storage::Bookmark> for Bookmark {
    fn from(bookmark: storage::Bookmark) -> Self {
        Self {
            id: bookmark.id,
            parent: bookmark.parent,
            title: bookmark.title,
            url: bookmark.url,
            tags: bookmark.tags,
        }
    }
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct HistoryItem {
    pub id: i64,
    pub url: String,
    pub title: Option<String>,
    pub visited_at_millis: i64,
}

impl From<storage::HistoryItem> for HistoryItem {
    fn from(item: storage::HistoryItem) -> Self {
        Self { id: item.id, url: item.url, title: item.title, visited_at_millis: item.visited_at }
    }
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct SitePermission {
    pub host: String,
    pub permission: Permission,
    pub allowed: bool,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct CertificateInfo {
    pub subject: String,
    pub issuer: String,
    pub valid_from_millis: i64,
    pub valid_until_millis: i64,
    pub dns_names: Vec<String>,
    pub sha256: String,
    pub trusted: bool,
    /// Why it is not trusted, as a sentence for the user.
    pub problem: Option<String>,
}

impl From<browser_net::CertificateInfo> for CertificateInfo {
    fn from(info: browser_net::CertificateInfo) -> Self {
        Self {
            subject: info.subject,
            issuer: info.issuer,
            valid_from_millis: info.valid_from_millis,
            valid_until_millis: info.valid_until_millis,
            dns_names: info.dns_names,
            sha256: info.sha256,
            trusted: info.trusted,
            problem: info.problem,
        }
    }
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Performance {
    /// From the start of the app to the first frame of a page.
    pub startup_millis: Option<u32>,
    pub frames: u64,
    /// Frames that came at least half a screen refresh late.
    pub slow_frames: u64,
    pub median_frame_micros: u32,
    pub p95_frame_micros: u32,
    pub refresh_period_micros: u32,
    /// Memory in use by the whole app.
    pub resident_megabytes: u32,
}

/// Something on the page that a screen reader can stop at.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct AccessibleNode {
    pub id: u32,
    pub role: AccessibleRole,
    pub label: String,
    pub value: Option<String>,
    /// In surface pixels, like the other three.
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
    pub clickable: bool,
    pub checked: Option<bool>,
    pub disabled: bool,
}

impl From<engine::AccessibleNode> for AccessibleNode {
    fn from(node: engine::AccessibleNode) -> Self {
        let [left, top, right, bottom] = node.bounds;
        Self {
            id: node.id,
            role: node.role.into(),
            label: node.label,
            value: node.value,
            left,
            top,
            right,
            bottom,
            clickable: node.clickable,
            checked: node.checked,
            disabled: node.disabled,
        }
    }
}

#[derive(Clone, Debug, uniffi::Enum)]
pub enum AccessibilityAction {
    Click,
    Focus,
    ScrollForward,
    ScrollBackward,
    SetText { text: String },
}

impl From<AccessibilityAction> for engine::AccessibilityAction {
    fn from(action: AccessibilityAction) -> Self {
        match action {
            AccessibilityAction::Click => Self::Click,
            AccessibilityAction::Focus => Self::Focus,
            AccessibilityAction::ScrollForward => Self::ScrollForward,
            AccessibilityAction::ScrollBackward => Self::ScrollBackward,
            AccessibilityAction::SetText { text } => Self::SetText(text),
        }
    }
}

/// Implemented in Kotlin. Called on a background thread; must not block.
#[uniffi::export(with_foreign)]
pub trait BrowserListener: Send + Sync {
    fn on_state_changed(&self, state: BrowserState);
    fn on_downloads_changed(&self, downloads: Vec<DownloadInfo>);
    fn on_settings_changed(&self, settings: Settings);
    fn on_keyboard_requested(&self, multiline: bool);
    fn on_keyboard_dismissed(&self);
    /// Something the user should know, or asked for but could not be done.
    fn on_message(&self, message: String);
    /// Nothing will load until the app is restarted.
    fn on_engine_failed(&self, reason: String);
    fn on_prompt(&self, prompt: Prompt);
    /// The page no longer needs the answer.
    fn on_prompt_dismissed(&self, id: u64);
    /// Whether the finger that was just put down can pull to refresh.
    fn on_page_at_top(&self, at_top: bool);
    fn on_clipboard_write(&self, text: String);
    /// Answer with `Browser.provide_clipboard`.
    fn on_clipboard_read(&self, id: u64);
    /// Keep calling `Browser.provide_location` until it is not wanted any more.
    fn on_location_wanted(&self, high_accuracy: bool);
    fn on_location_not_wanted(&self);
    fn on_accessibility_tree(&self, nodes: Vec<AccessibleNode>);
}
