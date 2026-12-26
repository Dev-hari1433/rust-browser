//! Groups of tabs. A group lasts as long as there is a tab in it, or a closed one that could
//! come back.

use serde::{Deserialize, Serialize};

use crate::session::{SessionError, SessionManager};
use crate::tab::{Tab, TabId};

const MAX_NAME: usize = 60;
/// How many colours there are to choose from.
pub const COLORS: u8 = 8;

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(transparent)]
pub struct GroupId(pub u64);

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TabGroup {
    pub id: GroupId,
    /// May be empty.
    pub name: String,
    /// From 0 to [`COLORS`].
    pub color: u8,
    /// Only has tabs that are as private as this.
    pub private: bool,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct GroupSnapshot {
    pub id: GroupId,
    pub name: String,
    pub color: u8,
}

impl SessionManager {
    pub(crate) fn group(&self, id: GroupId) -> Option<&TabGroup> {
        self.groups.iter().find(|group| group.id == id)
    }

    /// Those with open tabs.
    pub fn groups(&self) -> impl Iterator<Item = &TabGroup> {
        self.groups.iter().filter(|group| self.tabs_in(group.id).next().is_some())
    }

    pub fn tabs_in(&self, group: GroupId) -> impl Iterator<Item = &Tab> {
        self.tabs.iter().filter(move |tab| tab.group == Some(group))
    }

    /// Makes a group of these tabs, which leave the groups they were in. All of them have to
    /// be private, or none. Without a colour, it gets one that is not in use yet.
    pub fn create_group(
        &mut self,
        tabs: &[TabId],
        name: &str,
        color: Option<u8>,
    ) -> Result<GroupId, SessionError> {
        let first = tabs.first().ok_or(SessionError::UnknownGroup)?;
        let private = self.tab(*first).ok_or(SessionError::UnknownTab(*first))?.is_private();
        self.last_group += 1;
        let id = GroupId(self.last_group);
        let color = color.unwrap_or_else(|| self.unused_color());
        self.groups.push(TabGroup { id, name: clean(name), color: color % COLORS, private });
        for tab in tabs {
            self.add_to_group(*tab, id)?;
        }
        Ok(id)
    }

    fn unused_color(&self) -> u8 {
        let uses = |color: &u8| self.groups().filter(|group| group.color == *color).count();
        (0..COLORS).min_by_key(uses).unwrap_or(0)
    }

    /// Puts a tab into a group, behind its last tab.
    pub fn add_to_group(&mut self, tab: TabId, group: GroupId) -> Result<(), SessionError> {
        let private = self.group(group).ok_or(SessionError::UnknownGroup)?.private;
        let from = self.tabs.iter().position(|known| known.id() == tab);
        let from = from.ok_or(SessionError::UnknownTab(tab))?;
        if self.tabs.get(from).is_none_or(|tab| tab.is_private() != private) {
            return Err(SessionError::UnknownGroup);
        }
        let mut moved = self.tabs.remove(from);
        moved.group = Some(group);
        let last = self.tabs.iter().rposition(|tab| tab.group == Some(group));
        self.tabs.insert(last.map_or(from, |last| last + 1), moved);
        self.prune_groups();
        Ok(())
    }

    pub fn remove_from_group(&mut self, tab: TabId) -> Result<(), SessionError> {
        let known = self.tabs.iter_mut().find(|known| known.id() == tab);
        known.ok_or(SessionError::UnknownTab(tab))?.group = None;
        self.prune_groups();
        Ok(())
    }

    pub fn change_group(&mut self, id: GroupId, name: &str, color: u8) -> Result<(), SessionError> {
        let group = self.groups.iter_mut().find(|group| group.id == id);
        let group = group.ok_or(SessionError::UnknownGroup)?;
        (group.name, group.color) = (clean(name), color % COLORS);
        Ok(())
    }

    /// Forgets the groups that no tab is in, not even a closed one.
    pub(crate) fn prune_groups(&mut self) {
        let closed = self.closed.iter().map(|closed| &closed.tab);
        let used: Vec<_> = self.tabs.iter().chain(closed).filter_map(|tab| tab.group).collect();
        self.groups.retain(|group| used.contains(&group.id));
    }

    pub(crate) fn saved_groups(&self, tabs: &[&Tab]) -> Vec<GroupSnapshot> {
        let is_saved = |group: &&TabGroup| tabs.iter().any(|tab| tab.group == Some(group.id));
        let saved = self.groups.iter().filter(|group| !group.private).filter(is_saved);
        saved
            .map(|group| GroupSnapshot {
                id: group.id,
                name: group.name.clone(),
                color: group.color,
            })
            .collect()
    }

    pub(crate) fn restore_groups(&mut self, groups: Vec<GroupSnapshot>) {
        for GroupSnapshot { id, name, color } in groups {
            self.last_group = self.last_group.max(id.0);
            self.groups.push(TabGroup { id, name, color: color % COLORS, private: false });
        }
    }
}

fn clean(name: &str) -> String {
    name.trim().chars().take(MAX_NAME).collect()
}

#[cfg(test)]
#[expect(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::tab::TabInput;

    fn open(session: &mut SessionManager, address: &str) -> TabId {
        let id = session.open(false);
        let url = url::Url::parse(address).unwrap();
        session.apply(id, TabInput::Navigate(url.clone())).unwrap();
        session.apply(id, TabInput::HistoryChanged { urls: vec![url], current: 0 }).unwrap();
        id
    }

    fn order(session: &SessionManager) -> Vec<TabId> {
        session.tabs().iter().map(Tab::id).collect()
    }

    #[test]
    fn tabs_of_a_group_stay_together() {
        let mut session = SessionManager::default();
        session.set_inherit_groups(true);
        let [a, b, c, d] = ["https://a.test", "https://b.test", "https://c.test", "https://d.test"]
            .map(|address| open(&mut session, address));
        let group = session.create_group(&[a, c], "  Trip ", None).unwrap();
        assert_eq!(order(&session), [a, c, b, d]);
        session.add_to_group(d, group).unwrap();
        assert_eq!(order(&session), [a, c, d, b]);
        assert_eq!(session.groups().next().unwrap().name, "Trip");

        let child = session.open_from(a, false).unwrap();
        assert_eq!(session.tab(child).unwrap().group(), Some(group));
        session.set_inherit_groups(false);
        let child = session.open_from(a, false).unwrap();
        assert_eq!(session.tab(child).unwrap().group(), None);

        let other = session.create_group(&[b], "", None).unwrap();
        let colors: Vec<_> = session.groups().map(|group| group.color).collect();
        assert_eq!(colors, [0, 1], "easy to tell apart");
        session.change_group(other, "Work", 5).unwrap();
        session.remove_from_group(b).unwrap();
        assert_eq!(session.groups().count(), 1);
        assert!(session.change_group(other, "Gone", 0).is_err());
        assert!(session.create_group(&[], "", None).is_err());
    }

    #[test]
    fn a_closed_group_comes_back_as_one() {
        let mut session = SessionManager::default();
        let (a, b) = (open(&mut session, "https://a.test"), open(&mut session, "https://b.test"));
        let rest = open(&mut session, "https://c.test");
        let group = session.create_group(&[a, b], "Trip", Some(3)).unwrap();
        session.close_all(&[a, b]);
        assert_eq!((order(&session), session.groups().count()), (vec![rest], 0));
        session.undo_close().unwrap();
        assert_eq!(session.tabs_in(group).count(), 2);
        assert_eq!(session.groups().next().unwrap().color, 3);
    }

    #[test]
    fn groups_survive_a_restart_but_private_ones_do_not() {
        let mut session = SessionManager::default();
        let normal = open(&mut session, "https://a.test");
        let private = session.open_private(false);
        let group = session.create_group(&[normal], "Trip", Some(2)).unwrap();
        session.create_group(&[private], "Secret", None).unwrap();
        assert!(session.add_to_group(private, group).is_err());

        let snapshot = session.snapshot();
        assert!(!serde_json::to_string(&snapshot).unwrap().contains("Secret"));
        let mut later = SessionManager::default();
        later.restore(snapshot);
        let restored = later.groups().next().unwrap().clone();
        assert_eq!((restored.name.as_str(), restored.color), ("Trip", 2));
        assert_eq!(later.tabs_in(restored.id).count(), 1);
        let next = open(&mut later, "https://b.test");
        assert_ne!(later.create_group(&[next], "", None).unwrap(), restored.id);
    }
}
