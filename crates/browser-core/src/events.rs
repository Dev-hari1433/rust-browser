//! Typed, multi-subscriber notifications about browser state.

use tokio::sync::broadcast;
use url::Url;

use crate::downloads::DownloadId;
use crate::tab::{TabId, TabState};

/// Events a slow subscriber may fall behind by before it misses some and
/// observes [`broadcast::error::RecvError::Lagged`].
const CAPACITY: usize = 512;

/// Events carry the new value, but a subscriber that lagged should re-read the
/// state it cares about rather than try to reconstruct what it missed.
#[derive(Clone, Debug, PartialEq)]
pub enum BrowserEvent {
    TabOpened(TabId),
    TabClosed(TabId),
    ActiveTabChanged(Option<TabId>),
    LoadStateChanged {
        tab: TabId,
        state: TabState,
        progress: u8,
    },
    UrlChanged {
        tab: TabId,
        url: Url,
    },
    TitleChanged {
        tab: TabId,
        title: Option<String>,
    },
    HistoryChanged {
        tab: TabId,
        can_go_back: bool,
        can_go_forward: bool,
    },
    /// Something without an event of its own changed: whether the tab has a live
    /// page, or its [`TabDetails`](crate::tab::TabDetails).
    TabChanged(TabId),
    /// The last private tab closed, so everything private must be forgotten.
    PrivateSessionEnded,
    /// A download was added or any part of it changed.
    DownloadChanged(DownloadId),
    DownloadRemoved(DownloadId),
    /// The request policy stopped a request.
    RequestBlocked {
        tab: Option<TabId>,
        url: Url,
        reason: String,
    },
    /// A text field gained focus and wants the soft keyboard.
    KeyboardRequested {
        tab: TabId,
        multiline: bool,
    },
    KeyboardDismissed {
        tab: TabId,
    },
    /// The rendering engine is gone; nothing will load until the app restarts.
    EngineFailed {
        reason: String,
    },
}

#[derive(Clone, Debug)]
pub struct EventBus {
    sender: broadcast::Sender<BrowserEvent>,
}

impl Default for EventBus {
    fn default() -> Self {
        Self { sender: broadcast::Sender::new(CAPACITY) }
    }
}

impl EventBus {
    pub fn subscribe(&self) -> broadcast::Receiver<BrowserEvent> {
        self.sender.subscribe()
    }

    /// Delivers to all current subscribers. Having none is not an error.
    /// Events are not logged, because they contain addresses and titles.
    pub fn publish(&self, event: BrowserEvent) {
        let _ = self.sender.send(event);
    }
}

#[cfg(test)]
mod tests {
    use tokio::sync::broadcast::error::RecvError;

    use super::*;

    #[tokio::test]
    async fn every_subscriber_sees_events_in_order() {
        let bus = EventBus::default();
        bus.publish(BrowserEvent::TabOpened(TabId(0)));
        let (mut first, mut second) = (bus.subscribe(), bus.subscribe());
        bus.publish(BrowserEvent::TabOpened(TabId(1)));
        bus.publish(BrowserEvent::TabClosed(TabId(1)));
        for subscriber in [&mut first, &mut second] {
            assert_eq!(subscriber.recv().await, Ok(BrowserEvent::TabOpened(TabId(1))));
            assert_eq!(subscriber.recv().await, Ok(BrowserEvent::TabClosed(TabId(1))));
        }
    }

    #[tokio::test]
    async fn a_stalled_subscriber_lags_without_blocking_the_publisher() {
        let bus = EventBus::default();
        let mut stalled = bus.subscribe();
        (0..CAPACITY as u64 + 5).for_each(|i| bus.publish(BrowserEvent::TabOpened(TabId(i))));
        assert_eq!(stalled.recv().await, Err(RecvError::Lagged(5)));
        assert_eq!(stalled.recv().await, Ok(BrowserEvent::TabOpened(TabId(5))));
    }
}
