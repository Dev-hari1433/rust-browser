//! Per-tab back/forward list.

use serde::{Deserialize, Serialize};
use url::Url;

/// Upper bound on remembered entries, matching the 50 other browsers keep.
pub const MAX_ENTRIES: usize = 50;

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct HistoryEntry {
    pub url: Url,
    #[serde(default)]
    pub title: Option<String>,
}

impl HistoryEntry {
    pub fn new(url: Url) -> Self {
        Self { url, title: None }
    }
}

/// A list of entries plus the current position.
///
/// The rendering engine is the authority while a page is live (it sees
/// `pushState`, redirects and fragment navigation), so [`Self::sync`] adopts the
/// engine's list. The other operations apply when there is no live engine list,
/// such as for a restored tab.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct NavigationHistory {
    entries: Vec<HistoryEntry>,
    current: usize,
}

impl NavigationHistory {
    pub fn entries(&self) -> &[HistoryEntry] {
        &self.entries
    }

    pub fn current_index(&self) -> Option<usize> {
        (!self.entries.is_empty()).then_some(self.current)
    }

    pub fn current(&self) -> Option<&HistoryEntry> {
        self.entries.get(self.current)
    }

    pub fn can_go_back(&self) -> bool {
        self.current > 0
    }

    pub fn can_go_forward(&self) -> bool {
        self.current + 1 < self.entries.len()
    }

    /// Commits a new navigation, discarding everything ahead of the current entry.
    pub fn push(&mut self, url: Url) {
        if self.current().is_some_and(|entry| entry.url == url) {
            return;
        }
        if !self.entries.is_empty() {
            self.entries.truncate(self.current + 1);
        }
        self.entries.push(HistoryEntry::new(url));
        self.enforce_limit(self.entries.len() - 1);
    }

    pub fn back(&mut self) -> Option<&HistoryEntry> {
        if !self.can_go_back() {
            return None;
        }
        self.current -= 1;
        self.current()
    }

    pub fn forward(&mut self) -> Option<&HistoryEntry> {
        if !self.can_go_forward() {
            return None;
        }
        self.current += 1;
        self.current()
    }

    /// Adopts the engine's list, keeping the titles of entries that are still in it.
    pub fn sync(&mut self, urls: Vec<Url>, current: usize) {
        let mut previous = std::mem::take(&mut self.entries);
        self.entries = urls
            .into_iter()
            .enumerate()
            .map(|(index, url)| {
                let title = previous
                    .get_mut(index)
                    .filter(|entry| entry.url == url)
                    .and_then(|entry| entry.title.take());
                HistoryEntry { url, title }
            })
            .collect();
        self.enforce_limit(current);
    }

    pub fn set_current_title(&mut self, title: Option<String>) {
        self.set_title(self.current, title);
    }

    pub(crate) fn set_title(&mut self, index: usize, title: Option<String>) {
        if let Some(entry) = self.entries.get_mut(index) {
            entry.title = title;
        }
    }

    /// Clamps `current` and drops entries until the list fits, preferring to drop
    /// the oldest but never the current one.
    fn enforce_limit(&mut self, current: usize) {
        self.current = current.min(self.entries.len().saturating_sub(1));
        let excess = self.entries.len().saturating_sub(MAX_ENTRIES);
        let from_front = excess.min(self.current);
        self.entries.drain(..from_front);
        self.current -= from_front;
        self.entries.truncate(MAX_ENTRIES);
    }

    /// Repairs a list read from disk, whose index may point anywhere.
    pub(crate) fn sanitized(mut self) -> Self {
        self.enforce_limit(self.current);
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(path: &str) -> Url {
        Url::parse(&format!("https://example.com/{path}")).unwrap()
    }

    fn history(paths: &[&str]) -> NavigationHistory {
        let mut history = NavigationHistory::default();
        paths.iter().for_each(|path| history.push(url(path)));
        history
    }

    #[test]
    fn empty_history_goes_nowhere() {
        let mut history = NavigationHistory::default();
        assert_eq!(history.current_index(), None);
        assert!(history.back().is_none() && history.forward().is_none());
    }

    #[test]
    fn back_forward_and_branching() {
        let mut history = history(&["a", "b", "c"]);
        assert_eq!(history.back().unwrap().url, url("b"));
        assert_eq!(history.back().unwrap().url, url("a"));
        assert!(history.back().is_none());
        assert_eq!(history.forward().unwrap().url, url("b"));

        history.push(url("d"));
        assert!(!history.can_go_forward());
        let urls: Vec<_> = history.entries().iter().map(|e| e.url.clone()).collect();
        assert_eq!(urls, [url("a"), url("b"), url("d")]);
    }

    #[test]
    fn repeating_the_current_url_is_not_a_navigation() {
        let mut history = history(&["a", "b"]);
        history.back();
        history.push(url("a"));
        assert!(history.can_go_forward());
    }

    #[test]
    fn sync_keeps_titles_of_surviving_entries() {
        let mut history = history(&["a", "b"]);
        history.set_current_title(Some("B".into()));
        history.sync(vec![url("a"), url("b"), url("c")], 2);
        assert_eq!(history.entries()[1].title.as_deref(), Some("B"));
        assert_eq!(history.current().unwrap().url, url("c"));

        history.sync(vec![url("a"), url("x")], 99);
        assert_eq!(history.current_index(), Some(1));
        assert_eq!(history.current().unwrap().title, None);
        history.sync(vec![], 3);
        assert_eq!(history.current_index(), None);
    }

    #[test]
    fn length_is_bounded_and_keeps_the_current_entry() {
        let mut history = NavigationHistory::default();
        (0..MAX_ENTRIES + 10).for_each(|i| history.push(url(&i.to_string())));
        assert_eq!(history.entries().len(), MAX_ENTRIES);
        assert_eq!(history.current().unwrap().url, url(&(MAX_ENTRIES + 9).to_string()));

        let many: Vec<_> = (0..MAX_ENTRIES + 10).map(|i| url(&i.to_string())).collect();
        history.sync(many, 3);
        assert_eq!(history.entries().len(), MAX_ENTRIES);
        assert_eq!(history.current().unwrap().url, url("3"));
    }
}
