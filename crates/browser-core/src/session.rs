//! The set of open tabs, which one is active, and saving/restoring them.

use std::ops::RangeInclusive;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};
use std::{fs, io};

use serde::{Deserialize, Serialize};
use thiserror::Error;
use url::Url;

use crate::events::{BrowserEvent, EventBus};
use crate::groups::{GroupId, GroupSnapshot, TabGroup};
use crate::history::NavigationHistory;
use crate::persist::write_atomically;
use crate::tab::{Security, Tab, TabDetails, TabId, TabIdAllocator, TabInput, TransitionError};

const SNAPSHOT_VERSION: u32 = 1;
/// Closing a whole group counts once.
const MAX_CLOSED: usize = 25;
/// Together, however many there were in one group.
const MAX_CLOSED_TABS: usize = 200;
const MAX_ARCHIVED_TABS: usize = 200;
const ZOOM_PERCENT: RangeInclusive<u32> = 25..=500;

#[derive(Debug, Error)]
pub enum SessionError {
    #[error("{0} does not exist")]
    UnknownTab(TabId),
    #[error("this group does not exist")]
    UnknownGroup,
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
    /// See [`Tab::engine_state`].
    #[serde(default)]
    pub engine_state: Option<String>,
    #[serde(default)]
    pub group: Option<GroupId>,
    /// When it was last used, in milliseconds since 1970; 0 if that is not known.
    #[serde(default)]
    pub used_at: i64,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct SessionSnapshot {
    pub version: u32,
    pub active: Option<usize>,
    pub tabs: Vec<TabSnapshot>,
    #[serde(default)]
    pub groups: Vec<GroupSnapshot>,
    /// Put away because nobody used them for a long time.
    #[serde(default)]
    pub archived: Vec<TabSnapshot>,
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

/// How urgently the system wants memory back.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MemoryPressure {
    Moderate,
    Critical,
}

impl MemoryPressure {
    fn live_tabs_to_keep(self) -> usize {
        match self {
            Self::Moderate => 3,
            Self::Critical => 1,
        }
    }
}

/// A closed tab and where it was in the strip.
#[derive(Debug)]
pub(crate) struct ClosedTab {
    index: usize,
    pub(crate) tab: Tab,
    /// The same for tabs that were closed together.
    batch: u64,
}

/// Owns every [`Tab`] and publishes an event for each observable change.
#[derive(Debug, Default)]
pub struct SessionManager {
    pub(crate) tabs: Vec<Tab>,
    active: Option<TabId>,
    /// The most recent one is last. Never contains a private tab.
    pub(crate) closed: Vec<ClosedTab>,
    batches: u64,
    /// Normal tabs that nobody used for a long time. The most recent one is last.
    pub(crate) archived: Vec<Tab>,
    /// In the order in which they were made, including those that only closed tabs are in.
    pub(crate) groups: Vec<TabGroup>,
    pub(crate) last_group: u64,
    /// Whether tabs that a page opens join the group of its tab.
    inherits_groups: bool,
    /// Private tabs that are gone, but whose last pop-up may still be on its way.
    closed_private: Vec<TabId>,
    /// Counts activations. A counter orders them reliably, unlike the clock.
    activations: u64,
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

    pub fn set_inherit_groups(&mut self, wanted: bool) {
        self.inherits_groups = wanted;
    }

    fn group_for_child_of(&self, opener: TabId) -> Option<GroupId> {
        self.tab(opener).and_then(Tab::group).filter(|_| self.inherits_groups)
    }

    pub fn id_allocator(&self) -> TabIdAllocator {
        self.ids.clone()
    }

    /// Adds and activates a tab the engine opened on behalf of a page
    /// (`window.open`, `target=_blank`), next to its opener and as private as it.
    pub fn adopt_popup(&mut self, id: TabId, opener: TabId) {
        let index = self.index_of(opener).map_or(self.tabs.len(), |index| index + 1);
        let private =
            self.tab(opener).is_some_and(Tab::is_private) || self.closed_private.contains(&opener);
        let mut tab = if private { Tab::new_private(id) } else { Tab::new(id) };
        tab.mark_live();
        tab.opener = Some(opener);
        tab.group = self.group_for_child_of(opener);
        self.insert(index, tab);
        self.set_active(Some(id));
    }

    /// Opens a blank normal tab at the end of the strip.
    pub fn open(&mut self, activate: bool) -> TabId {
        let id = self.ids.next_id();
        self.open_tab(Tab::new(id), activate)
    }

    /// Like [`Self::open`], for a tab that is never saved nor offered for undo.
    pub fn open_private(&mut self, activate: bool) -> TabId {
        let id = self.ids.next_id();
        self.open_tab(Tab::new_private(id), activate)
    }

    /// Opens a blank tab for a link of `opener`, next to it and as private as it.
    pub fn open_from(&mut self, opener: TabId, activate: bool) -> Result<TabId, SessionError> {
        let index = self.index_of(opener)? + 1;
        let id = self.ids.next_id();
        let private = self.tab(opener).is_some_and(Tab::is_private);
        let mut tab = if private { Tab::new_private(id) } else { Tab::new(id) };
        tab.opener = Some(opener);
        tab.group = self.group_for_child_of(opener);
        self.insert(index, tab);
        if activate {
            self.set_active(Some(id));
        }
        Ok(id)
    }

    fn open_tab(&mut self, tab: Tab, activate: bool) -> TabId {
        let id = tab.id();
        self.insert(self.tabs.len(), tab);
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

    /// Activates the next or previous tab of the same kind (private or normal).
    /// Returns the new active tab, or `None` when there is none in that direction.
    pub fn switch(&mut self, forward: bool) -> Option<TabId> {
        let index = self.index_of(self.active?).ok()?;
        let private = self.tabs.get(index)?.is_private();
        let target = if forward {
            self.tabs.iter().skip(index + 1).find(|tab| tab.is_private() == private)
        } else {
            self.tabs.iter().take(index).rfind(|tab| tab.is_private() == private)
        }?
        .id();
        self.set_active(Some(target));
        Some(target)
    }

    /// Closes a tab. If it was active, the tab that opened it takes over, or else the
    /// nearest one of the same kind to its left, or to its right; only then a tab of
    /// the other kind. Returns the tab that is active afterwards.
    pub fn close(&mut self, id: TabId) -> Result<Option<TabId>, SessionError> {
        self.batches += 1;
        let closed = self.close_in_batch(id);
        self.prune_groups();
        closed
    }

    /// Closes several tabs, which one undo brings back together.
    pub fn close_all(&mut self, ids: &[TabId]) {
        self.batches += 1;
        for id in ids {
            let _ = self.close_in_batch(*id);
        }
        self.prune_groups();
    }

    fn close_in_batch(&mut self, id: TabId) -> Result<Option<TabId>, SessionError> {
        let index = self.index_of(id)?;
        let tab = self.tabs.remove(index);
        let (private, opener) = (tab.is_private(), tab.opener);
        if private {
            self.closed_private.push(id);
        } else if tab.url().is_some() {
            self.closed.push(ClosedTab { index, tab, batch: self.batches });
            self.limit_closed_tabs();
        }
        self.bus.publish(BrowserEvent::TabClosed(id));
        if self.active == Some(id) {
            let opener = opener.filter(|opener| self.tab(*opener).is_some());
            self.set_active(opener.or_else(|| self.successor(index, private)));
        }
        if private && !self.tabs.iter().any(Tab::is_private) {
            self.bus.publish(BrowserEvent::PrivateSessionEnded);
        }
        Ok(self.active)
    }

    fn limit_closed_tabs(&mut self) {
        let batches = self.closed.chunk_by(|a, b| a.batch == b.batch).map(<[_]>::len);
        let batches: Vec<_> = batches.collect();
        let too_old = batches.iter().take(batches.len().saturating_sub(MAX_CLOSED)).sum::<usize>();
        let too_many = self.closed.len().saturating_sub(MAX_CLOSED_TABS);
        self.closed.drain(..too_old.max(too_many));
    }

    /// The tab that takes over from one that was at `index`.
    fn successor(&self, index: usize, private: bool) -> Option<TabId> {
        let nearest = |accept: &dyn Fn(&&Tab) -> bool| {
            let mut left = self.tabs.iter().take(index);
            left.rfind(accept).or_else(|| self.tabs.iter().skip(index).find(accept))
        };
        nearest(&|tab| tab.is_private() == private).or_else(|| nearest(&|_| true)).map(Tab::id)
    }

    pub fn can_undo_close(&self) -> bool {
        !self.closed.is_empty()
    }

    /// Brings back the normal tab that was closed last, or all that were closed together
    /// with it, where they were, and activates one of them. They have new ids and are
    /// hibernated; the returned URL needs loading.
    pub fn undo_close(&mut self) -> Option<(TabId, Url)> {
        let batch = self.closed.last()?.batch;
        let mut last = None;
        while let Some(closed) = self.closed.pop_if(|closed| closed.batch == batch) {
            last = self.bring_back(closed.index, closed.tab).or(last);
        }
        self.set_active(last.as_ref().map(|(id, _)| *id).or(self.active));
        last
    }

    /// The tabs that can be opened again, the latest first: closed ones, then archived ones.
    pub fn closed_tabs(&self) -> impl Iterator<Item = &Tab> {
        self.closed.iter().rev().map(|closed| &closed.tab)
    }

    pub fn archived_tabs(&self) -> impl Iterator<Item = &Tab> {
        self.archived.iter().rev()
    }

    /// Opens one of the closed or archived tabs again and activates it. The URL needs
    /// loading.
    pub fn reopen(&mut self, id: TabId) -> Option<(TabId, Url)> {
        let end = self.tabs.len();
        let (index, tab) =
            if let Some(at) = self.closed.iter().position(|closed| closed.tab.id() == id) {
                let ClosedTab { index, tab, .. } = self.closed.remove(at);
                (index, tab)
            } else {
                let at = self.archived.iter().position(|tab| tab.id() == id)?;
                (end, self.archived.remove(at))
            };
        let reopened = self.bring_back(index, tab)?;
        self.set_active(Some(reopened.0));
        Some(reopened)
    }

    fn bring_back(&mut self, index: usize, tab: Tab) -> Option<(TabId, Url)> {
        let url = tab.url()?.clone();
        let id = self.ids.next_id();
        self.insert(index.min(self.tabs.len()), tab.reopened(id));
        Some((id, url))
    }

    /// Makes closed tabs unrecoverable, for when the user clears browsing data.
    pub fn forget_closed_tabs(&mut self) {
        self.closed.clear();
        self.archived.clear();
        self.prune_groups();
    }

    /// Puts away the normal tabs that were last used before this time, except the active
    /// one and those in groups, which somebody sorted on purpose. Returns what was put away.
    pub fn archive_before(&mut self, time: i64) -> Vec<TabId> {
        let active = self.active;
        let is_old = |tab: &mut Tab| {
            tab.used_at < time
                && Some(tab.id()) != active
                && !tab.is_private()
                && tab.group.is_none()
                && tab.url().is_some()
        };
        let old: Vec<Tab> = self.tabs.extract_if(.., is_old).collect();
        let ids: Vec<_> = old.iter().map(Tab::id).collect();
        self.archived.extend(old);
        let excess = self.archived.len().saturating_sub(MAX_ARCHIVED_TABS);
        self.archived.drain(..excess);
        for id in &ids {
            self.bus.publish(BrowserEvent::TabClosed(*id));
        }
        ids
    }

    /// Empties a tab, as if it had just been opened.
    pub fn reset(&mut self, id: TabId) -> Result<(), SessionError> {
        self.update(id, Tab::reset)?;
        self.bus.publish(BrowserEvent::TabChanged(id));
        Ok(())
    }

    /// Records that the engine created a page for the tab. Loads do this too.
    pub fn mark_live(&mut self, id: TabId) -> Result<(), SessionError> {
        self.update(id, Tab::mark_live)
    }

    /// Records that the engine discarded the tab's page. The tab goes back to
    /// `Blank` but keeps its URL and title; reloading it brings back that URL only,
    /// because the engine cannot restore a back/forward list.
    pub fn hibernate(&mut self, id: TabId) -> Result<(), SessionError> {
        self.update(id, Tab::hibernate)
    }

    /// The tabs to hibernate so that at most `max_live` pages remain, least recently
    /// used first. The active tab always keeps its page, and tabs that are loading
    /// are chosen last.
    pub fn to_hibernate(&self, max_live: usize) -> Vec<TabId> {
        let is_active = |tab: &Tab| Some(tab.id()) == self.active;
        // The active tab counts even if its page is still to be created.
        let live = self.tabs.iter().filter(|tab| tab.is_live() || is_active(tab)).count();
        let excess = live.saturating_sub(max_live);
        let mut candidates: Vec<&Tab> = self
            .tabs
            .iter()
            // Without an address there would be nothing to bring back.
            .filter(|tab| tab.is_live() && !is_active(tab) && tab.url().is_some())
            .collect();
        candidates.sort_by_key(|tab| (tab.is_loading(), tab.last_used));
        candidates.into_iter().take(excess).map(Tab::id).collect()
    }

    /// Like [`Self::to_hibernate`]: keeps three pages, or only the active one.
    pub fn for_pressure(&self, pressure: MemoryPressure) -> Vec<TabId> {
        self.to_hibernate(pressure.live_tabs_to_keep())
    }

    /// Sets the zoom level, limited to what the engine supports.
    pub fn set_zoom_percent(&mut self, id: TabId, percent: u32) -> Result<(), SessionError> {
        let percent = percent.clamp(*ZOOM_PERCENT.start(), *ZOOM_PERCENT.end());
        self.update_details(id, |details| details.zoom_percent = percent)
    }

    pub fn set_desktop_mode(&mut self, id: TabId, enabled: bool) -> Result<(), SessionError> {
        self.update_details(id, |details| details.desktop_mode = enabled)
    }

    pub fn set_security(&mut self, id: TabId, security: Security) -> Result<(), SessionError> {
        self.update_details(id, |details| details.security = security)
    }

    pub fn set_reader_active(&mut self, id: TabId, active: bool) -> Result<(), SessionError> {
        self.update_details(id, |details| details.reader_active = active)
    }

    /// Covers the tab's page with the start page, or uncovers it.
    pub fn set_home(&mut self, id: TabId, home: bool) -> Result<(), SessionError> {
        self.update_details(id, |details| {
            details.home = home;
            details.home_first = false;
        })
    }

    /// Covers the tab's first page with the start page, as the step before it.
    pub fn go_before_first_page(&mut self, id: TabId) -> Result<(), SessionError> {
        self.update_details(id, |details| {
            details.home = true;
            details.home_first = true;
        })
    }

    /// Keeps what the engine needs to bring the page of a tab back.
    pub fn set_engine_state(
        &mut self,
        id: TabId,
        state: Option<String>,
    ) -> Result<(), SessionError> {
        self.tab_mut(id)?.engine_state = state;
        Ok(())
    }

    pub fn set_offline(&mut self, id: TabId, offline: bool) -> Result<(), SessionError> {
        self.update_details(id, |details| details.offline = offline)
    }

    pub fn count_blocked_request(&mut self, id: TabId, host: &str) -> Result<(), SessionError> {
        self.update(id, |tab| tab.count_blocked(host))
    }

    /// Records that a new thumbnail was stored.
    pub fn thumbnail_updated(&mut self, id: TabId) -> Result<(), SessionError> {
        self.update_details(id, |details| {
            // Skips 0, which means that there is none.
            details.thumbnail_version = details.thumbnail_version.checked_add(1).unwrap_or(1);
        })
    }

    fn update_details(
        &mut self,
        id: TabId,
        change: impl FnOnce(&mut TabDetails),
    ) -> Result<(), SessionError> {
        self.update(id, |tab| change(&mut tab.details))
    }

    fn update(&mut self, id: TabId, change: impl FnOnce(&mut Tab)) -> Result<(), SessionError> {
        let tab = self.tab_mut(id)?;
        let observable = |tab: &Tab| (tab.is_live(), tab.state(), tab.details);
        let before = observable(tab);
        change(tab);
        if before != observable(tab) {
            self.bus.publish(BrowserEvent::TabChanged(id));
        }
        Ok(())
    }

    /// Feeds one input to a tab and announces what changed.
    pub fn apply(&mut self, id: TabId, input: TabInput) -> Result<(), SessionError> {
        let tab = self.tab_mut(id)?;
        let is_navigation = matches!(input, TabInput::Navigate(_));
        let kind = EventKind::of(&input);
        if !tab.apply(input)? {
            return Ok(());
        }
        let event = kind.event(tab);
        if is_navigation {
            let (url, title) = (EventKind::Url.event(tab), EventKind::Title.event(tab));
            self.bus.publish(url);
            self.bus.publish(title);
        }
        self.bus.publish(event);
        Ok(())
    }

    /// What may be written to disk: the normal tabs. If the active tab is not among
    /// them, the most recently used one that is takes its place.
    pub fn snapshot(&self) -> SessionSnapshot {
        // Blank tabs are not worth restoring, so indices are computed after filtering.
        let saved: Vec<&Tab> = self
            .tabs
            .iter()
            .filter(|tab| !tab.is_private() && tab.history().current().is_some())
            .collect();
        let active = saved
            .iter()
            .enumerate()
            .max_by_key(|(_, tab)| (Some(tab.id()) == self.active, tab.last_used))
            .map(|(index, _)| index);
        let snapshot = |tab: &Tab| TabSnapshot {
            history: tab.history().clone(),
            engine_state: tab.engine_state.clone(),
            group: tab.group,
            used_at: tab.used_at,
        };
        SessionSnapshot {
            version: SNAPSHOT_VERSION,
            active,
            groups: self.saved_groups(&saved),
            tabs: saved.into_iter().map(snapshot).collect(),
            archived: self.archived.iter().map(snapshot).collect(),
        }
    }

    /// Appends the snapshot's tabs, hibernated, and returns for each the URL that
    /// needs loading once it is shown.
    pub fn restore(&mut self, snapshot: SessionSnapshot) -> Vec<(TabId, Url)> {
        let mut restored = Vec::new();
        let mut active = None;
        self.restore_groups(snapshot.groups);
        for saved in snapshot.archived {
            let history = saved.history.sanitized();
            if history.current().is_some() {
                let mut tab = Tab::restored(self.ids.next_id(), history, saved.engine_state);
                tab.used_at = saved.used_at;
                self.archived.push(tab);
            }
        }
        for (index, saved) in snapshot.tabs.into_iter().enumerate() {
            let history = saved.history.sanitized();
            let Some(url) = history.current().map(|entry| entry.url.clone()) else {
                continue;
            };
            let id = self.ids.next_id();
            let mut tab = Tab::restored(id, history, saved.engine_state);
            tab.group = saved.group.filter(|group| self.group(*group).is_some());
            self.insert(self.tabs.len(), tab);
            if saved.used_at > 0
                && let Ok(tab) = self.tab_mut(id)
            {
                tab.used_at = saved.used_at;
            }
            if snapshot.active == Some(index) {
                active = Some(id);
            }
            restored.push((id, url));
        }
        if let Some(id) = active.or_else(|| restored.first().map(|(id, _)| *id)) {
            self.set_active(Some(id));
        }
        self.prune_groups();
        restored
    }

    fn insert(&mut self, index: usize, mut tab: Tab) {
        let id = tab.id();
        // A tab opened in the background is wanted soon, so it counts as used.
        tab.last_used = self.next_activation();
        tab.used_at = now();
        self.tabs.insert(index, tab);
        self.bus.publish(BrowserEvent::TabOpened(id));
    }

    fn set_active(&mut self, id: Option<TabId>) {
        if self.active != id {
            let time = now();
            // The tab being left was in use until now.
            for used in [self.active, id].into_iter().flatten() {
                let now = self.next_activation();
                if let Ok(tab) = self.tab_mut(used) {
                    tab.last_used = now;
                    tab.used_at = time;
                }
            }
            self.active = id;
            self.bus.publish(BrowserEvent::ActiveTabChanged(id));
        }
    }

    fn next_activation(&mut self) -> u64 {
        self.activations += 1;
        self.activations
    }

    fn tab_mut(&mut self, id: TabId) -> Result<&mut Tab, SessionError> {
        self.tabs.iter_mut().find(|tab| tab.id() == id).ok_or(SessionError::UnknownTab(id))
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

/// In milliseconds since 1970.
fn now() -> i64 {
    let elapsed = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX)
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

    /// Opens a background tab with a finished page.
    fn open_loaded(session: &mut SessionManager, path: &str) -> TabId {
        let id = session.open(false);
        visit(session, id, &[path], 0);
        session.apply(id, TabInput::LoadFinished).unwrap();
        id
    }

    fn drain(events: &mut tokio::sync::broadcast::Receiver<BrowserEvent>) -> Vec<BrowserEvent> {
        std::iter::from_fn(|| events.try_recv().ok()).collect()
    }

    #[test]
    fn private_tabs_leave_no_trace() {
        let mut session = SessionManager::default();
        let older = open_loaded(&mut session, "older");
        let recent = open_loaded(&mut session, "recent");
        open_loaded(&mut session, "never-shown");
        session.activate(older).unwrap();
        session.activate(recent).unwrap();
        let private = session.open_private(true);
        visit(&mut session, private, &["secret"], 0);

        let snapshot = session.snapshot();
        assert!(!serde_json::to_string(&snapshot).unwrap().contains("secret"));
        assert_eq!((snapshot.tabs.len(), snapshot.active), (3, Some(1)));

        session.close(private).unwrap();
        assert!(!session.can_undo_close());
        assert!(session.undo_close().is_none());
    }

    #[test]
    fn popups_are_as_private_as_their_opener() {
        let mut session = SessionManager::default();
        let (normal, private) = (session.open(true), session.open_private(true));
        let mut popup_of = |opener| {
            let id = session.id_allocator().next_id();
            session.adopt_popup(id, opener);
            let popup = session.tab(id).unwrap();
            assert!(popup.is_live());
            (id, popup.is_private())
        };
        assert!(!popup_of(normal).1);
        let (popup, is_private) = popup_of(private);
        assert!(is_private);

        // The opener can close while the pop-up is on its way.
        session.close(private).unwrap();
        session.close(popup).unwrap();
        let late = session.id_allocator().next_id();
        session.adopt_popup(late, private);
        assert!(session.tab(late).unwrap().is_private());
    }

    #[test]
    fn closing_stays_among_tabs_of_the_same_kind() {
        let bus = EventBus::default();
        let mut events = bus.subscribe();
        let mut session = SessionManager::new(bus);
        let first = session.open_private(true);
        let normal = session.open(false);
        let second = session.open_private(true);
        drain(&mut events);

        assert_eq!(session.close(second).unwrap(), Some(first));
        assert!(!drain(&mut events).contains(&BrowserEvent::PrivateSessionEnded));
        assert_eq!(session.close(first).unwrap(), Some(normal));
        assert_eq!(
            drain(&mut events),
            [
                BrowserEvent::TabClosed(first),
                BrowserEvent::ActiveTabChanged(Some(normal)),
                BrowserEvent::PrivateSessionEnded,
            ]
        );
        session.close(normal).unwrap();
        assert!(!drain(&mut events).contains(&BrowserEvent::PrivateSessionEnded));
    }

    #[test]
    fn switching_skips_the_other_kind_and_stops_at_the_ends() {
        let mut session = SessionManager::default();
        assert_eq!(session.switch(true), None);
        let a = session.open(true);
        let private = session.open_private(false);
        let b = session.open(false);
        assert_eq!(session.switch(false), None);
        assert_eq!(session.switch(true), Some(b));
        assert_eq!(session.switch(true), None);
        assert_eq!(session.active_id(), Some(b));
        assert_eq!(session.switch(false), Some(a));
        session.activate(private).unwrap();
        assert_eq!((session.switch(true), session.switch(false)), (None, None));
    }

    #[test]
    fn closed_tabs_return_to_their_place_with_their_history() {
        let mut session = SessionManager::default();
        let first = open_loaded(&mut session, "first");
        let middle = session.open(true);
        visit(&mut session, middle, &["a", "b", "c"], 1);
        session.set_zoom_percent(middle, 150).unwrap();
        session.thumbnail_updated(middle).unwrap();
        let last = open_loaded(&mut session, "last");
        session.close(middle).unwrap();
        assert!(session.can_undo_close());

        let (reopened, address) = session.undo_close().unwrap();
        assert_ne!(reopened, middle);
        assert_eq!((address, session.active_id()), (url("b"), Some(reopened)));
        let order: Vec<_> = session.tabs().iter().map(Tab::id).collect();
        assert_eq!(order, [first, reopened, last]);
        let tab = session.tab(reopened).unwrap();
        assert!(tab.is_hibernated() && tab.state() == TabState::Blank);
        assert_eq!(tab.history().current_index(), Some(1));
        assert_eq!((tab.details().zoom_percent, tab.details().thumbnail_version), (150, 0));
        assert!(!session.can_undo_close());
    }

    #[test]
    fn only_the_last_closed_tabs_are_remembered() {
        let mut session = SessionManager::default();
        for index in 0..MAX_CLOSED + 2 {
            let tab = open_loaded(&mut session, &index.to_string());
            session.close(tab).unwrap();
        }
        let blank = session.open(true);
        session.close(blank).unwrap();
        let reopened: Vec<_> =
            std::iter::from_fn(|| session.undo_close()).map(|(_, url)| url).collect();
        let expected: Vec<_> =
            (2..MAX_CLOSED + 2).rev().map(|index| url(&index.to_string())).collect();
        assert_eq!(reopened, expected);

        let tab = session.active_id().unwrap();
        session.close(tab).unwrap();
        session.forget_closed_tabs();
        assert!(!session.can_undo_close());
    }

    #[test]
    fn tabs_closed_together_return_together() {
        let mut session = SessionManager::default();
        let tabs = ["a", "b", "c", "d"].map(|path| open_loaded(&mut session, path));
        session.close(tabs[1]).unwrap();
        session.close_all(&[tabs[0], tabs[2]]);
        let left: Vec<_> = session.closed_tabs().map(|tab| tab.url().unwrap().clone()).collect();
        assert_eq!(left, [url("c"), url("a"), url("b")]);
        session.undo_close().unwrap();
        let order = |session: &SessionManager| -> Vec<_> {
            session.tabs().iter().map(|tab| tab.url().unwrap().clone()).collect()
        };
        assert_eq!(order(&session), [url("a"), url("c"), url("d")]);
        let closed = session.closed_tabs().next().unwrap().id();
        let (reopened, address) = session.reopen(closed).unwrap();
        assert_eq!((address, session.active_id()), (url("b"), Some(reopened)));
        assert_eq!(order(&session), ["a", "b", "c", "d"].map(url));
        assert!(session.reopen(closed).is_none() && !session.can_undo_close());
    }

    #[test]
    fn unused_tabs_are_put_away_and_survive_a_restart() {
        let mut session = SessionManager::default();
        let (old, shown) = (open_loaded(&mut session, "old"), open_loaded(&mut session, "shown"));
        let private = session.open_private(false);
        session.activate(shown).unwrap();
        assert!(session.archive_before(1).is_empty());
        assert_eq!(session.archive_before(i64::MAX), [old]);
        assert!(session.tab(old).is_none() && session.tab(private).is_some());
        assert!(!session.can_undo_close(), "nobody closed it");

        let mut later = SessionManager::default();
        assert_eq!(later.restore(session.snapshot()).len(), 1);
        assert!(later.tabs()[0].used_at > 0);
        let archived = later.archived_tabs().next().unwrap().id();
        assert_eq!(later.reopen(archived).unwrap().1, url("old"));
        assert_eq!((later.tabs().len(), later.archived_tabs().count()), (2, 0));
    }

    #[test]
    fn the_least_recently_used_pages_are_hibernated_first() {
        let mut session = SessionManager::default();
        let tabs: Vec<_> =
            ["a", "b", "c", "d", "e"].map(|path| open_loaded(&mut session, path)).into();
        for index in [3, 1, 4, 0, 2] {
            session.activate(tabs[index]).unwrap();
        }
        assert!(session.to_hibernate(5).is_empty());
        assert_eq!(session.to_hibernate(3), [tabs[3], tabs[1]]);
        assert_eq!(session.for_pressure(MemoryPressure::Moderate), [tabs[3], tabs[1]]);
        let all_but_active = [tabs[3], tabs[1], tabs[4], tabs[0]];
        assert_eq!(session.for_pressure(MemoryPressure::Critical), all_but_active);
        assert_eq!(session.to_hibernate(0), all_but_active, "never the active one");

        // A loading page goes last, however long ago it was used.
        session.apply(tabs[3], TabInput::Reload).unwrap();
        assert_eq!(session.to_hibernate(3), [tabs[1], tabs[4]]);
        assert_eq!(session.to_hibernate(1), [tabs[1], tabs[4], tabs[0], tabs[3]]);

        session.hibernate(tabs[1]).unwrap();
        assert_eq!(session.to_hibernate(3), [tabs[4]]);
    }

    #[test]
    fn hibernated_and_restored_tabs_wake_on_reload() {
        let bus = EventBus::default();
        let mut events = bus.subscribe();
        let mut session = SessionManager::new(bus);
        let tab = session.open_private(true);
        visit(&mut session, tab, &["a", "b"], 1);
        drain(&mut events);
        session.hibernate(tab).unwrap();
        session.hibernate(tab).unwrap();
        assert_eq!(drain(&mut events), [BrowserEvent::TabChanged(tab)]);
        assert!(session.active().unwrap().is_hibernated());
        session.apply(tab, TabInput::Reload).unwrap();
        assert!(session.active().unwrap().is_live());

        let id = open_loaded(&mut session, "c");
        let mut later = SessionManager::default();
        later.restore(session.snapshot());
        assert!(later.active().unwrap().is_hibernated());
        assert!(later.to_hibernate(1).is_empty());
        assert!(matches!(later.hibernate(id), Err(SessionError::UnknownTab(_))));
    }

    #[test]
    fn details_announce_real_changes_once() {
        let bus = EventBus::default();
        let mut events = bus.subscribe();
        let mut session = SessionManager::new(bus);
        let tab = session.open(true);
        drain(&mut events);
        let mut changes = |change: &dyn Fn(&mut SessionManager) -> Result<(), SessionError>| {
            change(&mut session).unwrap();
            change(&mut session).unwrap();
            drain(&mut events)
        };
        let once = [BrowserEvent::TabChanged(tab)];
        assert_eq!(changes(&|session| session.set_zoom_percent(tab, 9000)), once);
        assert_eq!(changes(&|session| session.set_desktop_mode(tab, true)), once);
        assert_eq!(changes(&|session| session.set_security(tab, Security::Secure)), once);
        assert_eq!(changes(&|session| session.set_reader_active(tab, true)), once);
        assert_eq!(changes(&|session| session.mark_live(tab)), once);
        assert_eq!(changes(&|session| session.count_blocked_request(tab, "a.test")).len(), 2);
        assert_eq!(changes(&|session| session.thumbnail_updated(tab)).len(), 2);
        assert_eq!(
            *session.active().unwrap().details(),
            TabDetails {
                zoom_percent: 500,
                desktop_mode: true,
                blocked_requests: 2,
                thumbnail_version: 2,
                security: Security::Secure,
                reader_active: true,
                home: false,
                home_first: false,
                offline: false,
            }
        );
        assert!(session.set_desktop_mode(TabId(99), true).is_err());
    }

    #[test]
    fn closing_a_child_returns_to_its_opener() {
        let mut session = SessionManager::default();
        let first = session.open(true);
        let other = session.open(false);
        let a = session.open_from(first, false).unwrap();
        let b = session.open_from(first, true).unwrap();
        let order: Vec<_> = session.tabs().iter().map(Tab::id).collect();
        assert_eq!(order, [first, b, a, other]);
        assert_eq!(session.active_id(), Some(b));
        session.activate(a).unwrap();
        assert_eq!(session.close(a).unwrap(), Some(first), "and not its neighbour");
        session.close(first).unwrap();
        session.activate(b).unwrap();
        assert_eq!(session.close(b).unwrap(), Some(other));

        let private = session.open_private(true);
        let child = session.open_from(private, true).unwrap();
        assert!(session.tab(child).unwrap().is_private());
        assert_eq!(session.tab(child).unwrap().opener(), Some(private));
        assert!(session.open_from(first, true).is_err());
    }
}
