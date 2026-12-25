//! Questions a page has for the user, and their answers.

use browser_core::Url;

/// Identifies a prompt for as long as the process runs.
pub type PromptId = u64;

#[derive(Clone, Debug, PartialEq)]
pub enum Prompt {
    Alert {
        message: String,
    },
    Confirm {
        message: String,
    },
    Input {
        message: String,
        default: String,
    },
    Select {
        options: Vec<SelectOption>,
        selected: Vec<u32>,
        multiple: bool,
    },
    File {
        /// Such as `image/*` or `.pdf`. Empty if every file is welcome.
        types: Vec<String>,
        multiple: bool,
        /// The page asked for a photo or recording that is made now.
        capture: bool,
    },
    /// The values are written like those of an HTML input of the same kind.
    Date {
        kind: DateKind,
        default: String,
    },
    /// `#rrggbb`.
    Color {
        default: String,
    },
    /// The page has changes that would be lost.
    LeavePage,
    Permission(Permission),
    ContextMenu {
        link: Option<Url>,
        image: Option<Url>,
    },
    /// The server wants a user name and a password.
    SignIn {
        host: String,
        /// The last answer was wrong.
        again: bool,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SelectOption {
    pub id: u32,
    pub label: String,
    pub group: Option<String>,
    pub disabled: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DateKind {
    Date,
    Time,
    DateTime,
    Month,
    Week,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Permission {
    Geolocation,
    Camera,
    Microphone,
    CameraAndMicrophone,
    Notifications,
}

/// An answer that does not fit the prompt counts as [`Self::Dismiss`].
#[derive(Clone, Debug, PartialEq)]
pub enum PromptAnswer {
    Dismiss,
    Accept,
    Text(String),
    Options(Vec<u32>),
    /// Android's addresses of the files.
    Files(Vec<String>),
    Allow(bool),
    SignIn {
        user: String,
        password: String,
    },
}
