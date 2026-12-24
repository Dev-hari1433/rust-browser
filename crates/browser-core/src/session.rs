//! The set of open tabs, which one is active, and saving/restoring them.

use std::path::Path;
use std::{fs, io};

use serde::{Deserialize, Serialize};
use thiserror::Error;
use url::Url;

use crate::events::{BrowserEvent, EventBus};
use crate::history::NavigationHistory;
use crate::persist::write_atomically;
use crate::tab::{Tab, TabId, TabIdAllocator, TabInput, TransitionError};

const SNAPSHOT_VERSION: u32 = 1;

#[derive(Debug, Error)]
pub enum SessionError {
    #[error("{0} does not exist")]
    UnknownTab(TabId),
    #[error(transparent)]
    Transition(#[from] TransitionError),
    #[error("could not read or write the session: {0}")]
    Io(#[from] io::Error),
    #[error("the saved session is not valid: {0}")]
    Parse(#[from] serde_json::Error),
    #[error("the saved session uses unsupported version {0}")]
    UnsupportedVersion(u32),
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct TabSnapshot {
    pub history: NavigationHistory,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct SessionSnapshot {
    pub version: u32,
    pub active: Option<usize>,
    pub tabs: Vec<TabSnapshot>,
}

impl SessionSnapshot {
    /// Loads a saved session, or `None` if there is none yet.
    pub fn load(path: &Path) -> Result<Option<Self>, SessionError> {
        let bytes = match fs::read(path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        let snapshot: Self = serde_json::from_slice(&bytes)?;
        if snapshot.version != SNAPSHOT_VERSION {
            return Err(SessionError::UnsupportedVersion(snapshot.version));
        }
        Ok(Some(snapshot))
    }

    pub fn save(&self, path: &Path) -> Result<(), SessionError> {
        write_atomically(path, &serde_json::to_vec(self)?)?;
        Ok(())
    }
}

/// Owns every [`Tab`] and publishes an event for each observable change.
#[derive(Debug, Default)]
pub struct SessionManager {
    tabs: Vec<Tab>,
    active: Option<TabId>,
    ids: TabIdAllocator,
    bus: EventBus,
}

impl SessionManager {
    pub fn new(bus: EventBus) -> Self {
        Self { bus, ..Default::default() }
    }

    pub fn tabs(&self) -> &[Tab] {
        &self.tabs
    }

    pub fn tab(&self, id: TabId) -> Option<&Tab> {
        self.tabs.iter().find(|tab| tab.id() == id)
    }

    pub fn active_id(&self) -> Option<TabId> {
        self.active
    }

    pub fn active(&self) -> Option<&Tab> {
        self.tab(self.active?)
    }

    pub fn id_allocator(&self) -> TabIdAllocator {
        self.ids.clone()
    }

    /// Adds and activates a tab the engine opened on behalf of a page
    /// (`window.open`, `target=_blank`), next to its opener.
    pub fn adopt_popup(&mut self, id: TabId, opener: TabId) {
        let index = self.index_of(opener).map_or(self.tabs.len(), |index| index + 1);
        self.tabs.insert(index, Tab::new(id));
        self.bus.publish(BrowserEvent::TabOpened(id));
        self.set_active(Some(id));
    }

    /// Opens a blank tab at the end of the strip.
    pub fn open(&mut self, activate: bool) -> TabId {
        let id = self.ids.next_id();
        self.insert(Tab::new(id));
        if activate || self.active.is_none() {
            self.set_active(Some(id));
        }
        id
    }

    pub fn activate(&mut self, id: TabId) -> Result<(), SessionError> {
        self.index_of(id)?;
        self.set_active(Some(id));
        Ok(())
    }

    /// Closes a tab. If it was active, the tab to its left takes over (the opener,
    /// for a pop-up), or its right-hand neighbour when it was first. Returns the tab that is active afterwards.
    pub fn close(&mut self, id: TabId) -> Result<Option<TabId>, SessionError> {
        let index = self.index_of(id)?;
        self.tabs[index].apply(TabInput::Close)?;
        self.tabs.remove(index);
        self.bus.publish(BrowserEvent::TabClosed(id));
        if self.active == Some(id) {
            let successor = self.tabs.get(index.saturating_sub(1)).map(Tab::id);
            self.set_active(successor);
        }
        Ok(self.active)
    }

    /// Feeds one input to a tab and announces what changed.
    pub fn apply(&mut self, id: TabId, input: TabInput) -> Result<(), SessionError> {
        let index = self.index_of(id)?;
        let tab = &mut self.tabs[index];
        let is_navigation = matches!(input, TabInput::Navigate(_));
        let kind = EventKind::of(&input);
        if !tab.apply(input)? {
            return Ok(());
        }
        let tab = &self.tabs[index];
        if is_navigation {
            self.bus.publish(EventKind::Url.event(tab));
            self.bus.publish(EventKind::Title.event(tab));
        }
        self.bus.publish(kind.event(tab));
        Ok(())
    }

    pub fn snapshot(&self) -> SessionSnapshot {
        // Blank tabs are not worth restoring, so indices are computed after filtering.
        let saved: Vec<&Tab> =
            self.tabs.iter().filter(|tab| tab.history().current().is_some()).collect();
        SessionSnapshot {
            version: SNAPSHOT_VERSION,
            active: saved.iter().position(|tab| Some(tab.id()) == self.active),
            tabs: saved
                .into_iter()
                .map(|tab| TabSnapshot { history: tab.history().clone() })
                .collect(),
        }
    }

    /// Appends the snapshot's tabs and returns, for each, the URL that needs loading.
    pub fn restore(&mut self, snapshot: SessionSnapshot) -> Vec<(TabId, Url)> {
        let mut restored = Vec::new();
        let mut active = None;
        for (index, saved) in snapshot.tabs.into_iter().enumerate() {
            let history = saved.history.sanitized();
            let Some(url) = history.current().map(|entry| entry.url.clone()) else {
                continue;
            };
            let id = self.ids.next_id();
            self.insert(Tab::restored(id, history));
            if snapshot.active == Some(index) {
                active = Some(id);
            }
            restored.push((id, url));
        }
        if let Some(id) = active.or_else(|| restored.first().map(|(id, _)| *id)) {
            self.set_active(Some(id));
        }
        restored
    }

    fn insert(&mut self, tab: Tab) {
        let id = tab.id();
        self.tabs.push(tab);
        self.bus.publish(BrowserEvent::TabOpened(id));
    }

    fn set_active(&mut self, id: Option<TabId>) {
        if self.active != id {
            self.active = id;
            self.bus.publish(BrowserEvent::ActiveTabChanged(id));
        }
    }

    fn index_of(&self, id: TabId) -> Result<usize, SessionError> {
        self.tabs.iter().position(|tab| tab.id() == id).ok_or(SessionError::UnknownTab(id))
    }
}

/// Which event describes the effect of a [`TabInput`].
#[derive(Clone, Copy)]
enum EventKind {
    Load,
    Url,
    Title,
    History,
}

impl EventKind {
    fn of(input: &TabInput) -> Self {
        match input {
            TabInput::UrlChanged(_) => Self::Url,
            TabInput::TitleChanged(_) => Self::Title,
            TabInput::HistoryChanged { .. } => Self::History,
            _ => Self::Load,
        }
    }

    fn event(self, tab: &Tab) -> BrowserEvent {
        let id = tab.id();
        match (self, tab.url()) {
            (Self::Url, Some(url)) => BrowserEvent::UrlChanged { tab: id, url: url.clone() },
            (Self::Title, _) => {
                BrowserEvent::TitleChanged { tab: id, title: tab.title().map(str::to_owned) }
            }
            (Self::History, _) => BrowserEvent::HistoryChanged {
                tab: id,
                can_go_back: tab.history().can_go_back(),
                can_go_forward: tab.history().can_go_forward(),
            },
            (Self::Load | Self::Url, _) => BrowserEvent::LoadStateChanged {
                tab: id,
                state: tab.state(),
                progress: tab.progress(),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tab::TabState;

    fn url(path: &str) -> Url {
        Url::parse(&format!("https://example.com/{path}")).unwrap()
    }

    fn visit(session: &mut SessionManager, id: TabId, paths: &[&str], current: usize) {
        session.apply(id, TabInput::Navigate(url(paths[current]))).unwrap();
        let urls = paths.iter().map(|path| url(path)).collect();
        session.apply(id, TabInput::HistoryChanged { urls, current }).unwrap();
    }

    #[test]
    fn closing_the_active_tab_picks_a_neighbour() {
        let mut session = SessionManager::default();
        let (a, b, c) = (session.open(true), session.open(false), session.open(false));
        assert_eq!(session.active_id(), Some(a));
        session.activate(b).unwrap();
        assert_eq!(session.close(b).unwrap(), Some(a));
        assert_eq!(session.close(a).unwrap(), Some(c));
        assert_eq!(session.close(c).unwrap(), None);
        assert!(matches!(session.close(a), Err(SessionError::UnknownTab(_))));
        assert_ne!(session.open(true), a, "ids are never reused");
    }

    #[test]
    fn popups_sit_next_to_their_opener_and_return_to_it() {
        let mut session = SessionManager::default();
        let (opener, other) = (session.open(true), session.open(false));
        let popup = session.id_allocator().next_id();
        session.adopt_popup(popup, opener);
        let order: Vec<_> = session.tabs().iter().map(Tab::id).collect();
        assert_eq!(order, [opener, popup, other]);
        assert_eq!(session.active_id(), Some(popup));
        assert_eq!(session.close(popup).unwrap(), Some(opener));
    }

    #[test]
    fn publishes_exactly_what_changed() {
        let bus = EventBus::default();
        let mut events = bus.subscribe();
        let mut session = SessionManager::new(bus);
        let tab = session.open(true);
        session.apply(tab, TabInput::Navigate(url("a"))).unwrap();
        session.apply(tab, TabInput::LoadStarted).unwrap();
        session.apply(tab, TabInput::LoadFinished).unwrap();

        let received: Vec<_> = std::iter::from_fn(|| events.try_recv().ok()).collect();
        assert_eq!(
            received,
            [
                BrowserEvent::TabOpened(tab),
                BrowserEvent::ActiveTabChanged(Some(tab)),
                BrowserEvent::UrlChanged { tab, url: url("a") },
                BrowserEvent::TitleChanged { tab, title: None },
                BrowserEvent::LoadStateChanged { tab, state: TabState::Loading, progress: 10 },
                BrowserEvent::LoadStateChanged { tab, state: TabState::Complete, progress: 100 },
            ]
        );
    }

    #[test]
    fn sessions_survive_a_restart() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("session.json");
        assert!(SessionSnapshot::load(&path).unwrap().is_none());

        let mut session = SessionManager::default();
        let first = session.open(true);
        visit(&mut session, first, &["a", "b"], 0);
        session.open(false); // Blank, so not saved.
        let last = session.open(true);
        visit(&mut session, last, &["c"], 0);
        session.apply(last, TabInput::TitleChanged(Some("C".into()))).unwrap();
        session.snapshot().save(&path).unwrap();

        let mut session = SessionManager::default();
        let restored = session.restore(SessionSnapshot::load(&path).unwrap().unwrap());
        assert_eq!(
            restored.iter().map(|(_, url)| url.clone()).collect::<Vec<_>>(),
            [url("a"), url("c")]
        );
        let active = session.active().unwrap();
        assert_eq!((active.title(), active.state()), (Some("C"), TabState::Blank));
        assert!(session.tabs()[0].history().can_go_forward());
    }

    #[test]
    fn damaged_sessions_are_reported_or_repaired() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("session.json");
        fs::write(&path, "{").unwrap();
        assert!(matches!(SessionSnapshot::load(&path), Err(SessionError::Parse(_))));
        fs::write(&path, r#"{"version": 9, "active": null, "tabs": []}"#).unwrap();
        assert!(matches!(SessionSnapshot::load(&path), Err(SessionError::UnsupportedVersion(9))));

        fs::write(
            &path,
            r#"{"version":1,"active":7,"tabs":[
                {"history":{"entries":[{"url":"https://example.com/a"}],"current":42}},
                {"history":{"entries":[],"current":0}}]}"#,
        )
        .unwrap();
        let mut session = SessionManager::default();
        let restored = session.restore(SessionSnapshot::load(&path).unwrap().unwrap());
        assert_eq!(restored.len(), 1);
        assert_eq!(session.active_id(), Some(restored[0].0));
    }
}
