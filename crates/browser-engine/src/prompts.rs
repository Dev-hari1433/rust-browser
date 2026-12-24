//! Questions a page has for the user, and how the answers get back to it.

use std::path::PathBuf;

use browser_core::TabId;
use servo::{
    AuthenticationRequest, ContextMenu, ContextMenuAction, ContextMenuItem, EmbedderControlId,
    FilePicker, PermissionRequest, SelectElement, SelectElementOption,
    SelectElementOptionOrOptgroup, SimpleDialog, StringRequest,
};
use url::Url;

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
        /// Without the dot. Empty if every file is welcome.
        extensions: Vec<String>,
        multiple: bool,
    },
    Permission(Permission),
    ContextMenu {
        link: Option<Url>,
        image: Option<Url>,
        can_cut: bool,
        can_copy: bool,
        can_paste: bool,
        can_select_all: bool,
    },
    /// The server wants a user name and a password.
    SignIn {
        host: String,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SelectOption {
    pub id: u32,
    pub label: String,
    pub group: Option<String>,
    pub disabled: bool,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Permission {
    Geolocation,
    Camera,
    Microphone,
    /// Reading what the user copied elsewhere.
    Clipboard,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MenuAction {
    Cut,
    Copy,
    SelectAll,
}

/// An answer that does not fit the prompt counts as [`Self::Dismiss`].
#[derive(Clone, Debug, PartialEq)]
pub enum PromptAnswer {
    Dismiss,
    Accept,
    Text(String),
    Options(Vec<u32>),
    Files(Vec<PathBuf>),
    Allow(bool),
    Menu(MenuAction),
    SignIn { user: String, password: String },
}

/// What waits for the answer. Dropping any of these answers with a harmless default, so
/// a page never hangs on a prompt that went away.
pub(crate) enum Waiting {
    Dialog(SimpleDialog),
    Select(SelectElement),
    File(FilePicker),
    Permission(PermissionRequest),
    /// Whether the page may read the clipboard, and then what is in it.
    ClipboardPermission(StringRequest),
    ClipboardText(StringRequest),
    Menu(ContextMenu),
    SignIn(AuthenticationRequest),
}

pub(crate) struct PendingPrompt {
    pub tab: TabId,
    /// Set if Servo may withdraw the prompt.
    pub control: Option<EmbedderControlId>,
    pub waiting: Waiting,
}

impl Waiting {
    /// Returns the request again if the user allowed the clipboard to be read, for which
    /// its text is still missing.
    pub fn answer(self, answer: PromptAnswer) -> Option<StringRequest> {
        match (self, answer) {
            (Self::Dialog(SimpleDialog::Prompt(mut dialog)), PromptAnswer::Text(text)) => {
                dialog.set_current_value(&text);
                dialog.confirm();
            }
            (Self::Dialog(SimpleDialog::Confirm(dialog)), PromptAnswer::Accept) => dialog.confirm(),
            (Self::Select(mut select), PromptAnswer::Options(ids)) => {
                select.select(ids.into_iter().map(|id| id as usize).collect());
                select.submit();
            }
            (Self::File(mut picker), PromptAnswer::Files(paths)) if !paths.is_empty() => {
                picker.select(&paths);
                picker.submit();
            }
            (Self::Permission(request), PromptAnswer::Allow(true)) => request.allow(),
            (Self::Permission(request), _) => request.deny(),
            (Self::ClipboardPermission(request), PromptAnswer::Allow(true)) => {
                return Some(request);
            }
            (Self::ClipboardPermission(request), _) => {
                request.failure("The user did not allow it.".to_owned());
            }
            (Self::ClipboardText(request), PromptAnswer::Text(text)) => request.success(text),
            (Self::Menu(menu), PromptAnswer::Menu(action)) => menu.select(match action {
                MenuAction::Cut => ContextMenuAction::Cut,
                MenuAction::Copy => ContextMenuAction::Copy,
                MenuAction::SelectAll => ContextMenuAction::SelectAll,
            }),
            (Self::SignIn(request), PromptAnswer::SignIn { user, password }) => {
                request.authenticate(user, password);
            }
            // Dropping them says no.
            _ => {}
        }
        None
    }
}

pub(crate) fn dialog(dialog: &SimpleDialog) -> Prompt {
    let message = dialog.message().to_owned();
    match dialog {
        SimpleDialog::Alert(_) => Prompt::Alert { message },
        SimpleDialog::Confirm(_) => Prompt::Confirm { message },
        SimpleDialog::Prompt(dialog) => {
            Prompt::Input { message, default: dialog.current_value().to_owned() }
        }
    }
}

pub(crate) fn select(select: &SelectElement) -> Prompt {
    let mut options = Vec::new();
    let mut add = |option: &SelectElementOption, group: Option<&String>| {
        options.push(SelectOption {
            id: option.id as u32,
            label: option.label.clone(),
            group: group.cloned(),
            disabled: option.is_disabled,
        });
    };
    for entry in select.options() {
        match entry {
            SelectElementOptionOrOptgroup::Option(option) => add(option, None),
            SelectElementOptionOrOptgroup::Optgroup { label, options } => {
                options.iter().for_each(|option| add(option, Some(label)));
            }
        }
    }
    Prompt::Select {
        options,
        selected: select.selected_options().into_iter().map(|id| id as u32).collect(),
        multiple: select.allow_select_multiple(),
    }
}

pub(crate) fn file(picker: &FilePicker) -> Prompt {
    Prompt::File {
        extensions: picker.filter_patterns().iter().map(|pattern| pattern.0.clone()).collect(),
        multiple: picker.allow_select_multiple(),
    }
}

/// `None` if there is nothing to offer at this place.
pub(crate) fn context_menu(menu: &ContextMenu) -> Option<Prompt> {
    let offers = |wanted: ContextMenuAction| {
        menu.items().iter().any(|item| {
            matches!(item, ContextMenuItem::Item { action, enabled: true, .. } if *action == wanted)
        })
    };
    let element = menu.element_info();
    let [can_cut, can_copy, can_paste, can_select_all] = [
        ContextMenuAction::Cut,
        ContextMenuAction::Copy,
        ContextMenuAction::Paste,
        ContextMenuAction::SelectAll,
    ]
    .map(offers);
    let (link, image) = (element.link_url.clone(), element.image_url.clone());
    let useful = link.is_some() || image.is_some();
    (useful || can_cut || can_copy || can_paste || can_select_all).then_some(Prompt::ContextMenu {
        link,
        image,
        can_cut,
        can_copy,
        can_paste,
        can_select_all,
    })
}
