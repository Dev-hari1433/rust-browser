//! Calls the listener in Kotlin.

use std::sync::Arc;

use browser_core::BrowserEvent;
use tokio::sync::broadcast::{self, error::RecvError};
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::sync::watch;

use crate::guard::contain;
use crate::types::{
    AccessibleNode, BrowserListener, BrowserState, DownloadInfo, InternalPage, Prompt, Settings,
};

/// What the user interface has to know that is not part of a state, so that every
/// single one counts.
pub(crate) enum Notice {
    Message(String),
    Settings(Settings),
    Prompt(Prompt),
    PromptDismissed(u64),
    PageAtTop(bool),
    ClipboardWrite(String),
    ClipboardRead(u64),
    LocationWanted { high_accuracy: bool },
    LocationNotWanted,
    AccessibilityTree(Vec<AccessibleNode>),
    InternalPage(InternalPage),
}

/// A separate task, so that a slow listener delays only itself; it then receives the
/// latest state instead of every one it missed.
pub(crate) async fn notify(
    mut events: broadcast::Receiver<BrowserEvent>,
    mut state: watch::Receiver<BrowserState>,
    mut downloads: watch::Receiver<Vec<DownloadInfo>>,
    mut notices: UnboundedReceiver<Notice>,
    listener: Arc<dyn BrowserListener>,
) {
    // Tells about the downloads of the last launch.
    downloads.mark_changed();
    loop {
        // UniFFI turns an exception thrown by the listener into a panic, which must not
        // end this task.
        tokio::select! {
            changed = state.changed() => {
                if changed.is_err() {
                    return;
                }
                let latest = state.borrow_and_update().clone();
                contain("browser listener", || listener.on_state_changed(latest));
            },
            Ok(()) = downloads.changed() => {
                let latest = downloads.borrow_and_update().clone();
                contain("browser listener", || listener.on_downloads_changed(latest));
            },
            event = events.recv() => match event {
                Ok(event) => {
                    contain("browser listener", || on_event(&*listener, event));
                },
                Err(RecvError::Lagged(missed)) => tracing::warn!(missed, "listener fell behind"),
                Err(RecvError::Closed) => return,
            },
            Some(notice) = notices.recv() => {
                contain("browser listener", || on_notice(&*listener, notice));
            },
        }
    }
}

fn on_event(listener: &dyn BrowserListener, event: BrowserEvent) {
    match event {
        BrowserEvent::KeyboardRequested { multiline, .. } => {
            listener.on_keyboard_requested(multiline);
        }
        BrowserEvent::KeyboardDismissed { .. } => listener.on_keyboard_dismissed(),
        BrowserEvent::EngineFailed { reason } => listener.on_engine_failed(reason),
        // Everything else is part of `BrowserState` or the list of downloads.
        _ => {}
    }
}

fn on_notice(listener: &dyn BrowserListener, notice: Notice) {
    match notice {
        Notice::Message(text) => listener.on_message(text),
        Notice::Settings(settings) => listener.on_settings_changed(settings),
        Notice::Prompt(prompt) => listener.on_prompt(prompt),
        Notice::PromptDismissed(id) => listener.on_prompt_dismissed(id),
        Notice::PageAtTop(at_top) => listener.on_page_at_top(at_top),
        Notice::ClipboardWrite(text) => listener.on_clipboard_write(text),
        Notice::ClipboardRead(id) => listener.on_clipboard_read(id),
        Notice::LocationWanted { high_accuracy } => listener.on_location_wanted(high_accuracy),
        Notice::LocationNotWanted => listener.on_location_not_wanted(),
        Notice::AccessibilityTree(nodes) => listener.on_accessibility_tree(nodes),
        Notice::InternalPage(page) => listener.on_internal_page(page),
    }
}
