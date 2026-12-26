//! More of what Kotlin can call: the start page, saved pages, what users add to websites,
//! and the diagnostics.

use std::path::Path;
use std::sync::PoisonError;
use std::sync::mpsc;

use browser_core::{
    BUILT_IN_ENGINES, GroupId, SearchEngine as Engine, TabId, Url, resolve_input, site_of,
    tombstone,
};
use browser_ext::{Site, UserScript};
use browser_net::{DiagnosticServer, search_suggestions, strip_tracking};

use crate::browser::{ANSWER, Browser, converted};
use crate::controller::Input;
use crate::diagnostics::{self, Server, version_info};
use crate::services::crash_reports;
use crate::types::{
    AdblockInfo, BlockedHost, BrowserError, ClearOptions, ClosedTab, ConsoleMessage, CrashReport,
    LoggedRequest, SavedPage, SearchEngine, Shortcut, Suggestion, SuggestionKind, TabHistoryEntry,
    UserContent, UserContentKind, VersionInfo,
};

const MAX_SEARCH_SUGGESTIONS: usize = 6;
const MAX_CUSTOM_ENGINES: usize = 30;
const TOP_HOSTS: usize = 20;
const MAX_HIDDEN_SITES: usize = 200;
/// Writes a report about a crash outside of Rust. Works without a `Browser`, because there
/// may be none yet.
#[uniffi::export]
pub fn record_crash(data_dir: String, source: String, summary: String, details: String) {
    if let Err(error) = crash_reports(Path::new(&data_dir)).write(&source, &summary, &details) {
        tracing::error!(%error, "could not write a crash report");
    }
}

/// The readable part of Android's report about a crash in native code, or nothing if it
/// cannot be read.
#[uniffi::export]
pub fn describe_tombstone(bytes: Vec<u8>) -> Option<String> {
    tombstone::describe(&bytes)
}

/// As in the other half: whatever returns something belongs on a background thread.
#[uniffi::export]
impl Browser {
    /// Searches with one of the engines, whatever the text looks like.
    pub fn search_with(&self, engine: String, text: String) {
        self.input(Input::SearchWith { engine, text });
    }

    /// Opens a link of the current page in a new tab, which leads back to this one.
    pub fn open_link(&self, url: String, background: bool) {
        self.input(Input::OpenLink { url, background });
    }

    /// The address without what only serves to follow people around.
    pub fn clean_link(&self, url: String) -> String {
        let clean = Url::parse(&url).ok().and_then(|url| strip_tracking(&url));
        clean.map_or(url, String::from)
    }

    /// The tabs that can be opened again, the latest first, and then those that were put
    /// away.
    pub fn closed_tabs(&self) -> Vec<ClosedTab> {
        let (reply, answer) = mpsc::channel();
        self.input(Input::ClosedTabs(reply));
        answer.recv_timeout(ANSWER).unwrap_or_default()
    }

    /// Opens one of the `closed_tabs`.
    pub fn reopen_tab(&self, id: u64) {
        self.input(Input::Reopen(TabId(id)));
    }

    pub fn forget_closed_tabs(&self) {
        self.input(Input::ForgetClosedTabs);
    }

    /// Puts tabs, which have to be equally private, into a new group. Without a colour, it
    /// gets one that no other group has.
    pub fn create_group(&self, tabs: Vec<u64>, name: String, color: Option<u8>) {
        let tabs = tabs.into_iter().map(TabId).collect();
        self.input(Input::CreateGroup { tabs, name, color });
    }

    pub fn add_to_group(&self, tab: u64, group: u64) {
        self.input(Input::AddToGroup { tab: TabId(tab), group: GroupId(group) });
    }

    pub fn leave_group(&self, tab: u64) {
        self.input(Input::LeaveGroup(TabId(tab)));
    }

    pub fn change_group(&self, group: u64, name: String, color: u8) {
        self.input(Input::ChangeGroup { group: GroupId(group), name, color });
    }

    /// Opens an empty tab at the end of a group.
    pub fn new_tab_in_group(&self, group: u64) {
        self.input(Input::NewTabInGroup(GroupId(group)));
    }

    /// Closes the tabs in it as well. One undo brings all of them back.
    pub fn close_group(&self, group: u64) {
        self.input(Input::CloseGroup(GroupId(group)));
    }

    /// The tabs stay.
    pub fn dissolve_group(&self, group: u64) {
        self.input(Input::DissolveGroup(GroupId(group)));
    }

    /// Call when the user leaves with Exit. Closes the tabs that are not to be kept, and
    /// returns once everything is saved.
    pub fn exit(&self) {
        let (reply, answer) = mpsc::channel();
        self.input(Input::Exit(reply));
        let _ = answer.recv_timeout(ANSWER);
    }

    /// The sites that the user visits most, for the start page.
    pub fn frequent_sites(&self, limit: u32) -> Vec<Suggestion> {
        let hidden = self.services.config().hidden_top_sites;
        let more = u32::try_from(hidden.len()).unwrap_or(u32::MAX);
        let sites = self.services.storage.frequent_sites(limit.saturating_add(more));
        let sites = sites.unwrap_or_else(|error| {
            tracing::error!(%error, "could not read the frequent sites");
            Vec::new()
        });
        let host = |url: &str| Url::parse(url).ok().and_then(|url| site_of(&url));
        let shown = sites
            .into_iter()
            .filter(|site| host(&site.url).is_some_and(|host| !hidden.contains(&host)));
        let shown = shown.take(usize::try_from(limit).unwrap_or(usize::MAX));
        shown
            .map(|site| Suggestion {
                title: site.title,
                url: site.url,
                kind: SuggestionKind::History,
            })
            .collect()
    }

    /// Takes a site out of `frequent_sites`. The history keeps it.
    pub fn hide_frequent_site(&self, url: String) -> Result<(), BrowserError> {
        let Some(host) = Url::parse(&url).ok().and_then(|url| site_of(&url)) else {
            return Ok(());
        };
        self.services.change_config(|config| {
            let mut config = config.clone();
            config.hidden_top_sites.retain(|known| *known != host);
            config.hidden_top_sites.push(host);
            let excess = config.hidden_top_sites.len().saturating_sub(MAX_HIDDEN_SITES);
            config.hidden_top_sites.drain(..excess);
            Ok(config)
        })?;
        self.input(Input::ConfigChanged);
        Ok(())
    }

    /// Goes to an entry of `tab_history`.
    pub fn go_by(&self, steps: i32) {
        self.input(Input::GoBy(steps));
    }

    /// Where the current tab has been, the latest first.
    pub fn tab_history(&self) -> Vec<TabHistoryEntry> {
        let (reply, answer) = mpsc::channel();
        self.input(Input::TabHistory(reply));
        answer.recv_timeout(ANSWER).unwrap_or_default()
    }

    /// The listener gets a message when everything is gone.
    pub fn clear_data(&self, options: ClearOptions) {
        self.input(Input::ClearData(options));
    }

    /// Closes the tabs and deletes the traces they left: history, cookies, site data and
    /// the cache. In `private_only`, everything about private tabs and nothing else.
    /// Bookmarks, saved pages and downloads stay.
    pub fn burn(&self, private_only: bool) {
        self.input(if private_only { Input::BurnPrivate } else { Input::Burn });
    }

    /// The built-in ones first.
    pub fn search_engines(&self) -> Vec<SearchEngine> {
        let info = |engine: Engine, built_in| SearchEngine {
            name: engine.name,
            template: engine.template,
            built_in,
        };
        let custom = self.services.config().custom_search_engines;
        let built_in = BUILT_IN_ENGINES.iter().map(|engine| info(engine.engine(), true));
        built_in.chain(custom.into_iter().map(|engine| info(engine, false))).collect()
    }

    /// `template` has `%s` where the search terms go.
    pub fn add_search_engine(&self, name: String, template: String) -> Result<(), BrowserError> {
        let engine = Engine::custom(&name, &template)?;
        self.services.change_config(|config| {
            let mut config = config.clone();
            let same = |other: &str| other.eq_ignore_ascii_case(&engine.name);
            if BUILT_IN_ENGINES.iter().any(|known| same(known.name))
                || config.custom_search_engines.iter().any(|known| same(&known.name))
            {
                let message = format!("There is already a search engine called {}.", engine.name);
                return Err(BrowserError::Invalid(message));
            }
            if config.custom_search_engines.len() >= MAX_CUSTOM_ENGINES {
                return Err(BrowserError::Invalid("There are too many search engines.".into()));
            }
            config.custom_search_engines.push(engine.clone());
            Ok(config)
        })?;
        self.input(Input::ConfigChanged);
        Ok(())
    }

    /// Changes one that the user added.
    pub fn update_search_engine(
        &self,
        name: String,
        new_name: String,
        template: String,
    ) -> Result<(), BrowserError> {
        let engine = Engine::custom(&new_name, &template)?;
        self.services.change_config(|config| {
            let mut config = config.clone();
            let same = |other: &str| other.eq_ignore_ascii_case(&engine.name);
            let is_taken = BUILT_IN_ENGINES.iter().any(|known| same(known.name))
                || config
                    .custom_search_engines
                    .iter()
                    .any(|known| known.name != name && same(&known.name));
            if is_taken {
                let message = format!("There is already a search engine called {}.", engine.name);
                return Err(BrowserError::Invalid(message));
            }
            let known = config.custom_search_engines.iter_mut();
            let in_use = known
                .chain([&mut config.search_engine])
                .chain(config.private_search_engine.as_mut());
            for known in in_use.filter(|known| known.name == name) {
                known.clone_from(&engine);
            }
            Ok(config)
        })?;
        self.input(Input::ConfigChanged);
        Ok(())
    }

    /// If it was in use, the browser returns to its own default.
    pub fn remove_search_engine(&self, name: String) -> Result<(), BrowserError> {
        self.services.change_config(|config| {
            let mut config = config.clone();
            config.custom_search_engines.retain(|engine| engine.name != name);
            if config.search_engine.name == name
                && !BUILT_IN_ENGINES.iter().any(|known| known.name == name)
            {
                config.search_engine = Engine::default();
            }
            config.private_search_engine.take_if(|engine| engine.name == name);
            Ok(config)
        })?;
        self.input(Input::ConfigChanged);
        Ok(())
    }

    /// What the search engine suggests. Empty unless the user turned this on, for private
    /// tabs, and for anything that looks like an address: the engine must not learn those.
    pub fn search_suggestions(&self, text: String, private: bool) -> Vec<String> {
        let config = self.services.config();
        let (text, engine) = (text.trim(), &config.search_engine);
        if private || !config.search_suggestions || text.is_empty() || text.len() > 200 {
            return Vec::new();
        }
        let is_search = matches!((resolve_input(text, engine), engine.search_url(text)),
            (Ok(typed), Ok(search)) if typed == search);
        let Some(url) = engine.suggestions_url(text).filter(|_| is_search) else {
            return Vec::new();
        };
        let Some(network) = &self.network else { return Vec::new() };
        let answer = search_suggestions(&self.services.client, &url, MAX_SEARCH_SUGGESTIONS);
        network.block_on(answer).unwrap_or_else(|error| {
            tracing::info!(%error, "no search suggestions");
            Vec::new()
        })
    }

    pub fn shortcuts(&self) -> Vec<Shortcut> {
        converted(self.services.storage.shortcuts())
    }

    pub fn add_shortcut(&self, url: String, title: String) -> Result<i64, BrowserError> {
        Ok(self.services.storage.add_shortcut(&with_scheme(&url), &title)?)
    }

    pub fn update_shortcut(&self, shortcut: Shortcut) -> Result<(), BrowserError> {
        let Shortcut { id, title, url } = shortcut;
        Ok(self.services.storage.update_shortcut(id, &with_scheme(&url), &title)?)
    }

    pub fn remove_shortcut(&self, id: i64) -> Result<(), BrowserError> {
        Ok(self.services.storage.remove_shortcut(id)?)
    }

    /// Moves a shortcut to a place counted from 0.
    pub fn move_shortcut(&self, id: i64, to: u32) -> Result<(), BrowserError> {
        let to = usize::try_from(to).unwrap_or(usize::MAX);
        Ok(self.services.storage.move_shortcut(id, to)?)
    }

    /// Saves the current page with its pictures. The listener gets a message at the end.
    pub fn save_page(&self) {
        self.input(Input::SavePage);
    }

    pub fn saved_pages(&self) -> Vec<SavedPage> {
        converted(self.services.storage.saved_pages())
    }

    /// Shows a saved page, without any network.
    pub fn open_saved_page(&self, id: i64) {
        self.input(Input::OpenSaved(id));
    }

    pub fn delete_saved_page(&self, id: i64) -> Result<(), BrowserError> {
        self.services.saved.remove(id)
    }

    pub fn user_content(&self) -> Vec<UserContent> {
        converted(self.services.storage.user_content())
    }

    /// Checks and saves a script or style, and loads the page again to show the result.
    pub fn save_user_content(&self, content: UserContent) -> Result<i64, BrowserError> {
        let invalid = |error: &dyn ToString| BrowserError::Invalid(error.to_string());
        let mut content = content;
        match content.kind {
            UserContentKind::Script => {
                content.name =
                    UserScript::parse(&content.source).map_err(|error| invalid(&error))?.name;
                content.site.clear();
            }
            UserContentKind::Style => {
                let site: Site = content.site.parse().map_err(|error| invalid(&error))?;
                content.site = site.to_string();
                if content.source.trim().is_empty() {
                    return Err(BrowserError::Invalid("The style is empty.".to_owned()));
                }
                if content.name.trim().is_empty() {
                    content.name.clone_from(&content.site);
                }
            }
        }
        let id = self.services.storage.save_user_content(&content.into())?;
        self.user_content_changed();
        Ok(id)
    }

    pub fn enable_user_content(&self, id: i64, enabled: bool) -> Result<(), BrowserError> {
        self.services.storage.enable_user_content(id, enabled)?;
        self.user_content_changed();
        Ok(())
    }

    pub fn delete_user_content(&self, id: i64) -> Result<(), BrowserError> {
        self.services.storage.remove_user_content(id)?;
        self.user_content_changed();
        Ok(())
    }

    pub fn adblock_info(&self) -> AdblockInfo {
        let hosts = self.services.policy.log().top_blocked(TOP_HOSTS);
        AdblockInfo {
            top_hosts: hosts.into_iter().map(|(host, count)| BlockedHost { host, count }).collect(),
            lists: self.services.filters.info().into_iter().map(Into::into).collect(),
        }
    }

    pub fn version_info(&self) -> VersionInfo {
        version_info(&self.services.engine_version)
    }

    /// The latest first. Only recorded while the developer tools are on, and never for
    /// private tabs, like the console.
    pub fn request_log(&self, limit: u32) -> Vec<LoggedRequest> {
        let limit = usize::try_from(limit).unwrap_or(usize::MAX);
        self.services.policy.log().entries(limit).into_iter().map(Into::into).collect()
    }

    pub fn console_log(&self) -> Vec<ConsoleMessage> {
        self.services.console.messages()
    }

    pub fn clear_logs(&self) {
        self.services.clear_logs();
    }

    /// Where the diagnostic server answers, while it is on.
    pub fn diagnostics_address(&self) -> Option<String> {
        let server = self.server.lock().unwrap_or_else(PoisonError::into_inner);
        server.as_ref().map(|server| server.address.clone())
    }

    /// Reports about crashes, the latest first. They stay here unless the user shares them.
    pub fn crash_reports(&self) -> Vec<CrashReport> {
        self.services.crashes.list().into_iter().map(Into::into).collect()
    }

    pub fn delete_crash_reports(&self) -> Result<(), BrowserError> {
        self.services.crashes.clear().map_err(|error| BrowserError::Storage(error.to_string()))
    }
}

impl Browser {
    fn user_content_changed(&self) {
        self.services.load_user_content();
        self.input(Input::PageLookChanged);
    }

    /// Starts or stops the diagnostic server, as the settings say.
    pub(crate) fn run_diagnostic_server(&self) {
        let wanted = self.services.config().diagnostic_server;
        let mut server = self.server.lock().unwrap_or_else(PoisonError::into_inner);
        if !wanted {
            *server = None;
            return;
        }
        let (None, Some(network)) = (&*server, &self.network) else { return };
        match network.block_on(DiagnosticServer::bind()) {
            Ok(bound) => {
                let address = bound.address().to_owned();
                let (services, clock) = (self.services.clone(), self.clock());
                let task = network.spawn(bound.run(move || {
                    let services = services.clone();
                    async move { diagnostics::report(&services, clock) }
                }));
                *server = Some(Server { address, task });
            }
            Err(error) => tracing::error!(%error, "could not start the diagnostic server"),
        }
    }
}

/// People leave out what browsers add.
fn with_scheme(address: &str) -> String {
    let address = address.trim();
    if address.contains("://") { address.to_owned() } else { format!("https://{address}") }
}
