//! Downloads filter lists, keeps them on disk and compiles them.
//!
//! The directory holds each list as text, `lists.json` with what is needed to ask
//! the server for changes, and `engine.dat` with the compiled rules, because parsing
//! the lists takes much longer than reading the result. Everything can be deleted at
//! any time; the copies that came with the browser are used then.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError, RwLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use adblock::Engine;
use adblock::lists::{ExpiresInterval, read_list_metadata};
use browser_core::write_atomically;
use bytes::Bytes;
use flate2::read::MultiGzDecoder;
use http::header::{
    ACCEPT_ENCODING, CONTENT_ENCODING, ETAG, HeaderMap, HeaderName, IF_MODIFIED_SINCE,
    IF_NONE_MATCH, LAST_MODIFIED,
};
use http::{HeaderValue, StatusCode};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;
use url::Url;

use crate::blocker::{BUILT_IN_RULES, COOKIE_NOTICE_RULES, engine_from_lists, with_resources};
use crate::client::{HttpClient, HttpError, read_body};

/// Copies of the lists for the time until the first download. See `lists/README.md`.
macro_rules! bundled {
    ($name:literal) => {
        Some(include_bytes!(concat!("../lists/", $name, ".txt.gz")).as_slice())
    };
}

const UBLOCK: &str = "https://ublockorigin.github.io/uAssetsCDN/filters/";

const SOURCES: [Source; 12] = [
    Source {
        bundled: bundled!("easylist"),
        ..Source::new("easylist", "https://easylist.to/easylist/easylist.txt")
    },
    Source {
        bundled: bundled!("easyprivacy"),
        ..Source::new("easyprivacy", "https://easylist.to/easylist/easyprivacy.txt")
    },
    Source { bundled: bundled!("ubo-filters"), ..Source::ublock("ubo-filters", "filters.min.txt") },
    Source {
        // Short on purpose: it only holds what cannot wait for the other lists.
        min_rules: 50,
        bundled: bundled!("ubo-quick-fixes"),
        ..Source::ublock("ubo-quick-fixes", "quick-fixes.min.txt")
    },
    Source { bundled: bundled!("ubo-privacy"), ..Source::ublock("ubo-privacy", "privacy.min.txt") },
    Source { bundled: bundled!("ubo-unbreak"), ..Source::ublock("ubo-unbreak", "unbreak.min.txt") },
    Source {
        bundled: bundled!("adguard-mobile"),
        ..Source::new(
            "adguard-mobile",
            "https://filters.adtidy.org/extension/ublock/filters/11.txt",
        )
    },
    Source {
        bundled: bundled!("adguard-popups"),
        ..Source::new(
            "adguard-popups",
            "https://filters.adtidy.org/extension/ublock/filters/19.txt",
        )
    },
    Source {
        bundled: bundled!("adguard-app-banners"),
        ..Source::new(
            "adguard-app-banners",
            "https://filters.adtidy.org/extension/ublock/filters/20.txt",
        )
    },
    Source::ublock("ubo-annoyances", "annoyances-others.txt"),
    Source {
        annoyances: true,
        ..Source::new("cookie-notices", "https://secure.fanboy.co.nz/fanboy-cookiemonster.txt")
    },
    Source {
        annoyances: true,
        bundled: bundled!("ubo-cookies"),
        ..Source::ublock("ubo-cookies", "annoyances-cookies.txt")
    },
];

/// Limits a list as text, both on the wire and after decompression.
const MAX_LIST: usize = 20 * 1024 * 1024;
const MAX_ENGINE: usize = 100 * 1024 * 1024;
const MAX_STATES: usize = 64 * 1024;
const MAX_VALIDATOR: usize = 1024;
/// A list that the user chose can be as short as they like.
const MIN_CUSTOM_RULES: usize = 1;
/// The real lists have tens of thousands; anything below this is not one of them.
const MIN_RULES: usize = 1000;
const HEADER_LINES: usize = 30;
const MAX_VERSION: usize = 60;
const DEFAULT_EXPIRY_HOURS: u16 = 4 * 24;
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(180);
/// Part of the cache key: change it when rules are compiled differently.
const ENGINE_VERSION: &[u8] = b"3";

#[derive(Debug, Error)]
pub enum FilterError {
    #[error("the filter list could not be downloaded: {0}")]
    Http(#[from] HttpError),
    #[error("downloading the filter list took too long")]
    TimedOut,
    #[error("the server did not send a filter list: {0}")]
    NotAList(&'static str),
    #[error("the filter list could not be stored: {0}")]
    Io(#[from] io::Error),
}

/// What an update did.
#[derive(Debug, Default)]
pub struct UpdateReport {
    /// Whether any list has new content. The caller should then
    /// [`load`](FilterStore::load) and install the rules again.
    pub changed: bool,
    /// Lists that could not be updated and keep their old content.
    pub failed: Vec<(&'static str, FilterError)>,
}

#[derive(Clone, Copy, Debug)]
struct Source {
    name: &'static str,
    /// What follows [`UBLOCK`] if `is_ublock`, otherwise the whole address.
    url: &'static str,
    is_ublock: bool,
    /// Only used if the user also wants cookie notices gone.
    annoyances: bool,
    min_rules: usize,
    /// Added by the user.
    custom: bool,
    /// Compressed with gzip.
    bundled: Option<&'static [u8]>,
}

impl Source {
    const fn new(name: &'static str, url: &'static str) -> Self {
        Self {
            name,
            url,
            is_ublock: false,
            annoyances: false,
            min_rules: MIN_RULES,
            custom: false,
            bundled: None,
        }
    }

    /// The text of the address stays in memory for good, so there may only be one of these
    /// for each list.
    fn custom(url: &str) -> Self {
        let digest = digest(url.as_bytes());
        let name = format!("custom-{}", digest.get(..16).unwrap_or(&digest));
        Self {
            min_rules: MIN_CUSTOM_RULES,
            custom: true,
            ..Self::new(String::leak(name), String::leak(url.to_owned()))
        }
    }

    const fn ublock(name: &'static str, file: &'static str) -> Self {
        Self { is_ublock: true, ..Self::new(name, file) }
    }

    fn address(&self) -> Result<Url, HttpError> {
        let base = if self.is_ublock { UBLOCK } else { "" };
        Url::parse(&format!("{base}{}", self.url)).map_err(|_| HttpError::Redirect)
    }

    fn bundled_text(&self) -> Option<String> {
        let bytes = read_bounded(MultiGzDecoder::new(self.bundled?), MAX_LIST).ok()??;
        String::from_utf8(bytes).ok()
    }
}

/// A list as the user can see it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ListInfo {
    pub name: &'static str,
    /// Where it comes from, if the user added it.
    pub custom_url: Option<String>,
    pub enabled: bool,
    /// As the authors of the list write it, if they do.
    pub version: Option<String>,
    /// When the server last confirmed the list, in seconds since 1970. `None` if it
    /// was never downloaded, so that the copy that came with the browser is in use.
    pub updated_at: Option<u64>,
    pub rules: u64,
}

/// What is known about the stored copy of a list.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
struct ListState {
    etag: Option<String>,
    last_modified: Option<String>,
    /// Digest of the text these headers belong to.
    sha256: String,
    /// When the server last confirmed the list, in seconds since 1970.
    checked_at: u64,
    expires_hours: u16,
    version: Option<String>,
    rules: u64,
}

impl ListState {
    fn is_due(&self, now: u64) -> bool {
        // A time in the future means that the clock was wrong then or is wrong now.
        now < self.checked_at || now - self.checked_at >= u64::from(self.expires_hours) * 3600
    }
}

type States = BTreeMap<String, ListState>;

/// Which lists the user wants.
#[derive(Debug, Default)]
struct Choices {
    disabled: Vec<String>,
    custom: Vec<Source>,
}

#[derive(Debug)]
pub struct FilterStore {
    directory: PathBuf,
    sources: Vec<Source>,
    choices: RwLock<Choices>,
    annoyances: AtomicBool,
    /// Only one update and one load at a time, as each writes files.
    updating: tokio::sync::Mutex<()>,
    loading: Mutex<()>,
}

impl FilterStore {
    pub fn new(directory: impl Into<PathBuf>) -> Self {
        Self {
            directory: directory.into(),
            sources: SOURCES.to_vec(),
            choices: RwLock::default(),
            annoyances: AtomicBool::new(false),
            updating: tokio::sync::Mutex::default(),
            loading: Mutex::default(),
        }
    }

    /// Whether to use rules against cookie notices as well. The caller should then
    /// [`load_notices`](Self::load_notices) and install them.
    pub fn set_annoyances(&self, wanted: bool) {
        self.annoyances.store(wanted, Ordering::Relaxed);
    }

    /// Which lists not to use, by their names, and the addresses of more. The caller should
    /// then [`load`](Self::load) and install the rules again. Returns whether that is
    /// necessary.
    pub fn choose(&self, disabled: &[String], custom: &[String]) -> bool {
        let mut choices = self.choices.write().unwrap_or_else(PoisonError::into_inner);
        let same = choices.custom.iter().map(|source| source.url).eq(custom.iter());
        if same && choices.disabled == disabled {
            return false;
        }
        let find = |url: &String| choices.custom.iter().find(|known| known.url == url).copied();
        let custom = custom.iter().map(|url| find(url).unwrap_or_else(|| Source::custom(url)));
        let custom = custom.collect();
        *choices = Choices { disabled: disabled.to_vec(), custom };
        true
    }

    /// All lists, and whether each is in use.
    fn sources(&self) -> Vec<(Source, bool)> {
        let choices = self.choices.read().unwrap_or_else(PoisonError::into_inner);
        let annoyances = self.annoyances.load(Ordering::Relaxed);
        let is_wanted = |source: &Source| {
            (annoyances || !source.annoyances)
                && !choices.disabled.iter().any(|name| name == source.name)
        };
        let all = self.sources.iter().chain(&choices.custom);
        all.map(|source| (*source, is_wanted(source))).collect()
    }

    fn active(&self) -> Vec<Source> {
        self.sources().into_iter().filter(|(_, wanted)| *wanted).map(|(it, _)| it).collect()
    }

    /// All lists, whether or not they are in use and were downloaded yet.
    pub fn info(&self) -> Vec<ListInfo> {
        let states = self.read_states();
        self.sources()
            .into_iter()
            .map(|(source, enabled)| {
                let source = &source;
                let state = states.get(source.name).filter(|_| self.list_path(source).is_file());
                let describe = |text: &str| (list_version(text), rules(text).count() as u64);
                // Older versions did not note these.
                let counted = state.filter(|state| state.rules == 0).and_then(|_| {
                    let text = String::from_utf8(read_file(&self.list_path(source), MAX_LIST)?);
                    text.ok().map(|text| describe(&text))
                });
                let known = state.map(|state| (state.version.clone(), state.rules));
                let bundled = || source.bundled_text().map(|text| describe(&text));
                let (version, rules) = counted.or(known).or_else(bundled).unwrap_or_default();
                let updated_at = state.map(|state| state.checked_at);
                let custom_url = source.custom.then(|| source.url.to_owned());
                ListInfo { name: source.name, custom_url, enabled, version, updated_at, rules }
            })
            .collect()
    }

    /// The rules against ads and trackers from all stored lists and the built-in ones.
    /// Takes a while, so it must not run on a thread that has other things to do.
    /// Whatever is missing or damaged is replaced by the copy that came with the browser.
    pub fn load(&self) -> Engine {
        self.load_rules(false, BUILT_IN_RULES, "engine.dat")
    }

    /// The same for the rules against cookie notices. `None` if they are not wanted.
    pub fn load_notices(&self) -> Option<Engine> {
        self.annoyances
            .load(Ordering::Relaxed)
            .then(|| self.load_rules(true, COOKIE_NOTICE_RULES, "notices.dat"))
    }

    fn load_rules(&self, annoyances: bool, built_in: &str, cache: &str) -> Engine {
        let _loading = self.loading.lock().unwrap_or_else(PoisonError::into_inner);
        let states = self.read_states();
        let active = self.active();
        let sources = || active.iter().filter(|source| source.annoyances == annoyances);
        let expected = engine_key(
            built_in,
            sources().map(|source| {
                let state = states.get(source.name).map(|state| state.sha256.clone());
                state.or_else(|| source.bundled.map(digest))
            }),
        );
        let path = self.directory.join(cache);
        if let Some(engine) = cached_engine(&path, &expected) {
            return engine;
        }

        // The digests describe what was really read, which an update may just have
        // replaced.
        let (lists, digests): (Vec<_>, Vec<_>) = sources()
            .map(|source| {
                let stored = read_file(&self.list_path(source), MAX_LIST)
                    .and_then(|bytes| String::from_utf8(bytes).ok());
                match stored {
                    Some(text) => {
                        let digest = digest(text.as_bytes());
                        (Some(text), Some(digest))
                    }
                    None => (source.bundled_text(), source.bundled.map(digest)),
                }
            })
            .unzip();
        let key = engine_key(built_in, digests.into_iter());
        let lists = lists
            .into_iter()
            .zip(sources())
            .filter_map(|(list, source)| Some((for_this_browser(&list?), source.is_ublock)));
        let engine = engine_from_lists(std::iter::once((built_in.to_owned(), true)).chain(lists));

        let mut file = key.to_vec();
        file.extend(engine.serialize());
        if let Err(error) = write_atomically(&path, &file) {
            tracing::warn!(%error, "could not store the compiled filter lists");
        }
        engine
    }

    /// Fetches the lists that are due, or all of them if `force` is set. Fails only if
    /// every list that was asked for failed. The old copy of a list stays in place
    /// until a new one has arrived completely.
    pub async fn update(
        &self,
        client: &HttpClient,
        force: bool,
    ) -> Result<UpdateReport, FilterError> {
        let _updating = self.updating.lock().await;
        let mut states = self.read_states();
        let mut report = UpdateReport::default();
        let mut succeeded = false;
        for source in &self.active() {
            let previous = states
                .get(source.name)
                .filter(|_| self.list_path(source).is_file())
                .cloned()
                .unwrap_or_default();
            if !force && !previous.is_due(now()) {
                succeeded = true;
                continue;
            }
            let outcome = match self.refresh(client, source, previous).await {
                Ok((state, changed)) => {
                    // The list is in place, whether or not its state can be saved.
                    report.changed |= changed;
                    states.insert(source.name.to_owned(), state);
                    self.write_states(&states)
                }
                Err(error) => Err(error),
            };
            match outcome {
                Ok(()) => succeeded = true,
                Err(error) => {
                    tracing::warn!(list = source.name, %error, "could not update a filter list");
                    report.failed.push((source.name, error));
                }
            }
        }
        if succeeded || report.changed || report.failed.is_empty() {
            Ok(report)
        } else {
            Err(report.failed.swap_remove(0).1)
        }
    }

    /// Asks the server for one list and stores it. Returns its new state and whether
    /// the content is different.
    async fn refresh(
        &self,
        client: &HttpClient,
        source: &Source,
        previous: ListState,
    ) -> Result<(ListState, bool), FilterError> {
        let path = self.list_path(source);
        let stored = {
            let path = path.clone();
            in_background(move || Ok(read_file(&path, MAX_LIST).map(|text| digest(&text)))).await?
        };
        // If the stored copy is damaged, only a complete new one helps.
        let is_intact = stored.is_some_and(|stored| stored == previous.sha256);
        let headers = if is_intact { validators(&previous) } else { Vec::new() };
        let is_conditional = !headers.is_empty();

        let url = source.address()?;
        let min_rules = source.min_rules;
        let gzip = (ACCEPT_ENCODING, HeaderValue::from_static("gzip"));
        let download = async {
            let response = client.get(&url, headers.into_iter().chain([gzip])).await?;
            match response.status() {
                StatusCode::OK => {
                    let headers = response.headers().clone();
                    Ok(Some((headers, read_body(response, MAX_LIST).await?)))
                }
                StatusCode::NOT_MODIFIED if is_conditional => Ok(None),
                status => Err(HttpError::Status(status)),
            }
        };
        let answer = tokio::time::timeout(DOWNLOAD_TIMEOUT, download)
            .await
            .map_err(|_| FilterError::TimedOut)??;
        let Some((headers, body)) = answer else {
            return Ok((ListState { checked_at: now(), ..previous }, false));
        };

        in_background(move || {
            let text = decode(&headers, body)?;
            check_list(&text, min_rules)?;
            let sha256 = digest(text.as_bytes());
            let changed = !is_intact || sha256 != previous.sha256;
            if changed {
                write_atomically(&path, text.as_bytes())?;
            }
            let state = ListState {
                etag: validator(&headers, ETAG),
                last_modified: validator(&headers, LAST_MODIFIED),
                sha256,
                checked_at: now(),
                expires_hours: expiry_hours(&text),
                version: list_version(&text),
                rules: rules(&text).count() as u64,
            };
            Ok((state, changed))
        })
        .await
    }

    fn read_states(&self) -> States {
        read_file(&self.states_path(), MAX_STATES)
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    fn write_states(&self, states: &States) -> Result<(), FilterError> {
        let bytes = serde_json::to_vec_pretty(states).map_err(io::Error::from)?;
        Ok(write_atomically(&self.states_path(), &bytes)?)
    }

    fn list_path(&self, source: &Source) -> PathBuf {
        self.directory.join(format!("{}.txt", source.name))
    }

    fn states_path(&self) -> PathBuf {
        self.directory.join("lists.json")
    }

    #[cfg(test)]
    fn engine_path(&self) -> PathBuf {
        self.directory.join("engine.dat")
    }
}

fn cached_engine(path: &Path, key: &[u8; 32]) -> Option<Engine> {
    let file = read_file(path, MAX_ENGINE)?;
    let serialized = file.strip_prefix(key)?;
    let mut engine = Engine::default();
    match engine.deserialize(serialized) {
        Ok(()) => Some(with_resources(engine)),
        Err(error) => {
            tracing::warn!(?error, "ignoring a damaged filter cache");
            None
        }
    }
}

/// Leaves out the parts of a list that are meant for other blockers. The parser takes
/// the marks for comments and would use all parts, even those that contradict.
fn for_this_browser(list: &str) -> String {
    let mut text = String::with_capacity(list.len());
    // Whether each open block applies, together with the blocks around it, and whether
    // its counterpart after `!#else` would.
    let mut blocks: Vec<(bool, bool)> = Vec::new();
    for line in list.lines() {
        let applies = blocks.last().is_none_or(|(applies, _)| *applies);
        let line = line.trim_end();
        if let Some(condition) = line.strip_prefix("!#if ") {
            let holds = holds(condition);
            blocks.push((applies && holds, applies && !holds));
        } else if line == "!#else" {
            if let Some(block) = blocks.last_mut() {
                block.0 = block.1;
            }
        } else if line == "!#endif" {
            blocks.pop();
        } else if applies && !line.starts_with('!') {
            text.push_str(line);
            text.push('\n');
        }
    }
    text
}

/// Evaluates a condition such as `(adguard && !env_mobile) || env_firefox`.
fn holds(condition: &str) -> bool {
    /// What is true for this browser. All other names are not.
    const FACTS: [&str; 4] = ["env_firefox", "env_mobile", "cap_user_stylesheet", "true"];

    let condition = condition.trim();
    let split = |operator: &str| {
        let mut depth = 0_i32;
        condition.char_indices().find_map(|(position, character)| {
            match character {
                '(' => depth += 1,
                ')' => depth -= 1,
                _ => {}
            }
            let (left, right) = condition.split_at_checked(position)?;
            (depth == 0).then_some((left, right.strip_prefix(operator)?))
        })
    };
    if let Some((left, right)) = split("||") {
        return holds(left) || holds(right);
    }
    if let Some((left, right)) = split("&&") {
        return holds(left) && holds(right);
    }
    if let Some(negated) = condition.strip_prefix('!') {
        return !holds(negated);
    }
    match condition.strip_prefix('(').and_then(|rest| rest.strip_suffix(')')) {
        Some(inner) => holds(inner),
        None => FACTS.contains(&condition),
    }
}

/// Runs file access and decompression where they do not hold up network traffic.
async fn in_background<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, FilterError> + Send + 'static,
) -> Result<T, FilterError> {
    tokio::task::spawn_blocking(work).await.map_err(io::Error::other)?
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

/// The contents of a file, or `None` if it cannot be read or is unreasonably large.
fn read_file(path: &Path, limit: usize) -> Option<Vec<u8>> {
    read_bounded(File::open(path).ok()?, limit).ok()?
}

/// Everything from `reader`, or `None` if that is more than `limit` bytes.
fn read_bounded(reader: impl Read, limit: usize) -> io::Result<Option<Vec<u8>>> {
    let mut bytes = Vec::new();
    reader.take(limit as u64 + 1).read_to_end(&mut bytes)?;
    Ok((bytes.len() <= limit).then_some(bytes))
}

fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Identifies the input that compiled rules were made from.
fn engine_key(built_in: &str, lists: impl Iterator<Item = Option<String>>) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(ENGINE_VERSION);
    hasher.update(built_in);
    for list in lists {
        hasher.update(b"\n");
        hasher.update(list.as_deref().unwrap_or("none"));
    }
    hasher.finalize().into()
}

fn validators(state: &ListState) -> Vec<(HeaderName, HeaderValue)> {
    [(IF_NONE_MATCH, &state.etag), (IF_MODIFIED_SINCE, &state.last_modified)]
        .into_iter()
        .filter_map(|(name, value)| Some((name, HeaderValue::from_str(value.as_ref()?).ok()?)))
        .collect()
}

fn validator(headers: &HeaderMap, name: HeaderName) -> Option<String> {
    let value = headers.get(name)?.to_str().ok()?;
    (value.len() <= MAX_VALIDATOR).then(|| value.to_owned())
}

fn decode(headers: &HeaderMap, body: Bytes) -> Result<String, FilterError> {
    let encoding = headers.get(CONTENT_ENCODING).map(HeaderValue::as_bytes).unwrap_or_default();
    let bytes = if encoding.eq_ignore_ascii_case(b"gzip") {
        read_bounded(MultiGzDecoder::new(&body[..]), MAX_LIST)
            .map_err(|_| FilterError::NotAList("the compressed data is damaged"))?
            .ok_or(HttpError::TooLarge)?
    } else if encoding.is_empty() || encoding.eq_ignore_ascii_case(b"identity") {
        body.into()
    } else {
        return Err(FilterError::NotAList("unknown compression"));
    };
    String::from_utf8(bytes).map_err(|_| FilterError::NotAList("not text"))
}

/// Tells a list from the login page of a public network, an error message or a
/// fragment. A bad list would silently turn protection off until the next update.
fn check_list(text: &str, min_rules: usize) -> Result<(), FilterError> {
    if !text.trim_start_matches('\u{feff}').trim_start().starts_with(['[', '!']) {
        return Err(FilterError::NotAList("no filter list header"));
    }
    if rules(text).take(min_rules).count() < min_rules {
        return Err(FilterError::NotAList("too few rules"));
    }
    Ok(())
}

fn rules(text: &str) -> impl Iterator<Item = &str> {
    text.lines().filter(|line| !line.trim().is_empty() && !line.starts_with(['!', '[', '<']))
}

/// What the header of a list says about its version. Some only have a date.
fn list_version(text: &str) -> Option<String> {
    let header = |name: &str| {
        text.lines().take(HEADER_LINES).find_map(|line| {
            let value = line.strip_prefix('!')?.trim_start().strip_prefix(name)?.trim();
            (!value.is_empty()).then(|| value.chars().take(MAX_VERSION).collect())
        })
    };
    header("Version:").or_else(|| header("Last modified:"))
}

fn expiry_hours(text: &str) -> u16 {
    match read_list_metadata(text).expires {
        Some(ExpiresInterval::Hours(hours)) => hours,
        Some(ExpiresInterval::Days(days)) => u16::from(days) * 24,
        None => DEFAULT_EXPIRY_HOURS,
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io::Write;
    use std::sync::Arc;
    use std::sync::atomic::AtomicUsize;

    use adblock::request::Request;
    use flate2::Compression;
    use flate2::write::GzEncoder;
    use http::Response;
    use http_body_util::Full;
    use hyper::body::Incoming;
    use tempfile::TempDir;

    use super::*;
    use crate::testing::{Answer, client, http_server};

    fn list(extra: &str) -> String {
        let mut text =
            format!("[Adblock Plus 2.0]\n! Expires: 2 days (update frequency)\n{extra}\n");
        for number in 0..MIN_RULES {
            text.push_str(&format!("||filler{number}.example^\n"));
        }
        text
    }

    fn text(body: impl Into<Bytes>) -> Answer {
        Response::new(Full::new(body.into()))
    }

    fn status(code: u16) -> Answer {
        Response::builder().status(code).body(Full::default()).unwrap()
    }

    /// A store whose lists `a` and `b` come from a local server.
    async fn store<F>(handler: F) -> (FilterStore, TempDir)
    where
        F: Fn(&str, &HeaderMap) -> Answer + Clone + Send + Sync + 'static,
    {
        let server = http_server(move |request: http::Request<Incoming>| {
            let response = handler(request.uri().path(), request.headers());
            async move { response }
        })
        .await;
        let directory = tempfile::tempdir().unwrap();
        let mut store = FilterStore::new(directory.path().join("filters"));
        store.sources = ["a", "b"]
            .map(|name| Source::new(name, String::leak(server.join(name).unwrap().into())))
            .to_vec();
        (store, directory)
    }

    fn blocks(engine: &Engine, host: &str) -> bool {
        let url = format!("https://{host}/x.js");
        let request = Request::new(&url, "https://page.example/", "script", "GET").unwrap();
        engine.check_network_request(&request).should_block()
    }

    fn age(store: &FilterStore, hours: u64) {
        let mut states = store.read_states();
        for state in states.values_mut() {
            state.checked_at -= hours * 3600;
        }
        store.write_states(&states).unwrap();
    }

    #[tokio::test]
    async fn lists_are_downloaded_when_due_and_confirmed_by_etag() {
        let requests = Arc::new(AtomicUsize::new(0));
        let counter = requests.clone();
        let (store, _directory) = store(move |path, headers| {
            counter.fetch_add(1, Ordering::Relaxed);
            assert_eq!(headers[ACCEPT_ENCODING], "gzip");
            if headers.get(IF_NONE_MATCH).is_some_and(|tag| tag == "\"v1\"") {
                return status(304);
            }
            assert!(!headers.contains_key(IF_NONE_MATCH));
            let mut answer = text(list(&format!("||{}.ads.example^", &path[1..])));
            answer.headers_mut().insert(ETAG, HeaderValue::from_static("\"v1\""));
            answer
        })
        .await;
        assert!(blocks(&store.load(), "ad.doubleclick.net"), "built-in rules without any list");

        let report = store.update(&client(), false).await.unwrap();
        assert!(report.changed && report.failed.is_empty());
        let engine = store.load();
        for host in ["a.ads.example", "b.ads.example", "ad.doubleclick.net"] {
            assert!(blocks(&engine, host), "{host}");
        }
        assert!(!blocks(&engine, "c.ads.example"));

        assert!(!store.update(&client(), false).await.unwrap().changed);
        assert_eq!(requests.load(Ordering::Relaxed), 2, "nothing was due");
        assert!(!store.update(&client(), true).await.unwrap().changed);
        assert_eq!(requests.load(Ordering::Relaxed), 4);

        age(&store, 47);
        store.update(&client(), false).await.unwrap();
        assert_eq!(requests.load(Ordering::Relaxed), 4, "the list says two days");
        age(&store, 1);
        store.update(&client(), false).await.unwrap();
        assert_eq!(requests.load(Ordering::Relaxed), 6);
        store.update(&client(), false).await.unwrap();
        assert_eq!(requests.load(Ordering::Relaxed), 6, "a 304 counts as checked");
    }

    #[tokio::test]
    async fn a_modification_date_is_enough() {
        const DATE: &str = "Wed, 21 Oct 2015 07:28:00 GMT";
        let conditional = Arc::new(AtomicUsize::new(0));
        let counter = conditional.clone();
        let (store, _directory) = store(move |_, headers| {
            assert!(!headers.contains_key(IF_NONE_MATCH));
            if headers.get(IF_MODIFIED_SINCE).is_some_and(|date| date == DATE) {
                counter.fetch_add(1, Ordering::Relaxed);
                return status(304);
            }
            let mut answer = text(list(""));
            answer.headers_mut().insert(LAST_MODIFIED, HeaderValue::from_static(DATE));
            answer
        })
        .await;
        assert!(store.update(&client(), false).await.unwrap().changed);
        assert!(!store.update(&client(), true).await.unwrap().changed);
        assert_eq!(conditional.load(Ordering::Relaxed), 2);
    }

    #[tokio::test]
    async fn lists_without_validators_are_compared() {
        let (store, _directory) = store(|_, headers| {
            assert!(!headers.contains_key(IF_NONE_MATCH));
            text(list("||same.example^"))
        })
        .await;
        assert!(store.update(&client(), true).await.unwrap().changed);
        assert!(!store.update(&client(), true).await.unwrap().changed);
    }

    #[tokio::test]
    async fn failures_keep_the_old_rules() {
        let round = Arc::new(AtomicUsize::new(0));
        let current = round.clone();
        let (store, _directory) = store(move |_, _| match current.load(Ordering::Relaxed) {
            0 => text(list("||ads.example^")),
            1 => status(500),
            2 => text(format!("<!DOCTYPE html>{}", list(""))),
            3 => text("[Adblock Plus 2.0]\n||one.example^\n"),
            4 => text(vec![0xff; 100_000]),
            5 => status(304),
            6 => {
                let mut answer = text("not gzip");
                answer.headers_mut().insert(CONTENT_ENCODING, HeaderValue::from_static("gzip"));
                answer
            }
            _ => {
                let mut answer = text(list(""));
                answer.headers_mut().insert(CONTENT_ENCODING, HeaderValue::from_static("br"));
                answer
            }
        })
        .await;
        store.update(&client(), false).await.unwrap();
        for failure in 1..=7 {
            round.store(failure, Ordering::Relaxed);
            assert!(store.update(&client(), true).await.is_err(), "round {failure}");
            fs::remove_file(store.engine_path()).ok();
            assert!(blocks(&store.load(), "ads.example"), "round {failure}");
        }
    }

    #[tokio::test]
    async fn the_user_chooses_the_lists() {
        let (mut store, _directory) =
            store(|path, _| text(list(&format!("||{}.ads.example^", &path[1..])))).await;
        let extra = store.sources.pop().unwrap();
        assert!(!store.choose(&[], &[]), "that is how it starts");
        assert!(store.choose(&[], &[extra.url.to_owned()]));
        assert!(!store.choose(&[], &[extra.url.to_owned()]));
        store.update(&client(), false).await.unwrap();
        let engine = store.load();
        assert!(blocks(&engine, "a.ads.example") && blocks(&engine, "b.ads.example"));
        let info = store.info();
        assert_eq!(info[1].custom_url.as_deref(), Some(extra.url));
        assert!(info[1].enabled && info[1].rules > 0);

        assert!(store.choose(&["a".to_owned()], &[extra.url.to_owned()]));
        let engine = store.load();
        assert!(!blocks(&engine, "a.ads.example") && blocks(&engine, "b.ads.example"));
        assert!(!store.info()[0].enabled);
        store.choose(&[], &[]);
        let engine = store.load();
        assert!(blocks(&engine, "a.ads.example") && !blocks(&engine, "b.ads.example"));
    }

    #[tokio::test]
    async fn one_failing_list_does_not_stop_the_other() {
        let (store, _directory) = store(|path, _| match path {
            "/a" => status(404),
            _ => text(list("||ads.example^")),
        })
        .await;
        let report = store.update(&client(), false).await.unwrap();
        assert!(report.changed);
        assert!(matches!(
            report.failed[..],
            [("a", FilterError::Http(HttpError::Status(StatusCode::NOT_FOUND)))]
        ));
        assert!(blocks(&store.load(), "ads.example"));
    }

    fn gzip(bytes: &[u8]) -> Vec<u8> {
        let mut encoder = GzEncoder::new(Vec::new(), Compression::best());
        encoder.write_all(bytes).unwrap();
        encoder.finish().unwrap()
    }

    #[tokio::test]
    async fn compressed_lists_are_unpacked_up_to_a_limit() {
        let bomb = gzip(&vec![b'!'; MAX_LIST + 1]);
        let (store, _directory) = store(move |path, _| {
            let body = match path {
                "/a" => bomb.clone(),
                _ => gzip(list("||ads.example^").as_bytes()),
            };
            let mut answer = text(body);
            answer.headers_mut().insert(CONTENT_ENCODING, HeaderValue::from_static("gzip"));
            answer
        })
        .await;
        let report = store.update(&client(), false).await.unwrap();
        assert!(matches!(report.failed[..], [("a", FilterError::Http(HttpError::TooLarge))]));
        assert!(blocks(&store.load(), "ads.example"));
        assert!(!store.list_path(&store.sources[0]).exists());
    }

    #[tokio::test]
    async fn compiled_rules_are_reused_and_replaced_when_damaged() {
        let round = Arc::new(AtomicUsize::new(1));
        let current = round.clone();
        let (store, _directory) = store(move |_, _| {
            text(list(&format!("||ads{}.example^", current.load(Ordering::Relaxed))))
        })
        .await;
        store.update(&client(), false).await.unwrap();
        store.load();
        let path = store.engine_path();
        let intact = fs::read(&path).unwrap();

        // With the texts gone, the rules can only come from the compiled copy.
        let texts: Vec<_> = store.sources.iter().map(|source| store.list_path(source)).collect();
        let saved: Vec<_> = texts.iter().map(|path| fs::read(path).unwrap()).collect();
        for path in &texts {
            fs::remove_file(path).unwrap();
        }
        assert!(blocks(&store.load(), "ads1.example"));
        for (path, text) in texts.iter().zip(saved) {
            fs::write(path, text).unwrap();
        }

        let mut flipped = intact.clone();
        let middle = flipped.len() / 2;
        flipped[middle] ^= 1;
        for damaged in [&b""[..], &intact[..40], &intact[..intact.len() - 1], &flipped] {
            fs::write(&path, damaged).unwrap();
            assert!(blocks(&store.load(), "ads1.example"));
            assert_eq!(fs::read(&path).unwrap().len(), intact.len(), "written again");
        }

        round.store(2, Ordering::Relaxed);
        assert!(store.update(&client(), true).await.unwrap().changed);
        let engine = store.load();
        assert!(blocks(&engine, "ads2.example") && !blocks(&engine, "ads1.example"));
    }

    #[tokio::test]
    async fn damaged_lists_are_fetched_again_in_full() {
        let (store, _directory) = store(|_, headers| {
            if headers.contains_key(IF_NONE_MATCH) {
                return status(304);
            }
            let mut answer = text(list("||ads.example^"));
            answer.headers_mut().insert(ETAG, HeaderValue::from_static("\"v1\""));
            answer
        })
        .await;
        store.update(&client(), false).await.unwrap();
        fs::write(store.list_path(&store.sources[0]), "junk").unwrap();
        fs::remove_file(store.list_path(&store.sources[1])).unwrap();
        assert!(store.update(&client(), true).await.unwrap().changed);
        for source in &store.sources {
            assert_eq!(
                fs::read_to_string(store.list_path(source)).unwrap(),
                list("||ads.example^")
            );
        }

        fs::write(store.states_path(), "{ not json").unwrap();
        assert!(blocks(&store.load(), "ads.example"));
        store.update(&client(), false).await.unwrap();
        assert_eq!(store.read_states().len(), 2);
    }

    #[tokio::test]
    async fn cookie_notices_are_a_separate_choice() {
        let (mut store, _directory) =
            store(|path, _| text(list(&format!("! Version: 2024{}\n||{0}.example^", &path[1..]))))
                .await;
        store.sources[1].annoyances = true;
        let used = |store: &FilterStore| {
            store.info().into_iter().filter(|list| list.enabled).collect::<Vec<_>>()
        };
        let nothing = ListInfo {
            name: "a",
            custom_url: None,
            enabled: true,
            version: None,
            updated_at: None,
            rules: 0,
        };
        assert_eq!(used(&store), [nothing]);

        store.update(&client(), false).await.unwrap();
        let info = used(&store);
        assert_eq!(info.len(), 1);
        assert_eq!(info[0].version.as_deref(), Some("2024a"));
        assert_eq!(info[0].rules, MIN_RULES as u64 + 1);
        assert!(info[0].updated_at.is_some_and(|time| time > 0));
        let engine = store.load();
        assert!(blocks(&engine, "a.example") && !blocks(&engine, "b.example"));
        assert!(!blocks(&engine, "cdn.cookielaw.org"));

        assert!(store.load_notices().is_none());
        store.set_annoyances(true);
        let notices = || store.load_notices().unwrap();
        assert!(blocks(&notices(), "cdn.cookielaw.org"), "built-in rules come first");
        assert!(store.update(&client(), false).await.unwrap().changed);
        assert!(blocks(&notices(), "b.example") && blocks(&notices(), "cdn.cookielaw.org"));
        assert!(!blocks(&notices(), "a.example"));
        assert!(blocks(&store.load(), "a.example") && !blocks(&store.load(), "b.example"));
        assert_eq!(used(&store).len(), 2);

        // As an older version left it.
        let mut states = store.read_states();
        states.get_mut("a").unwrap().rules = 0;
        store.write_states(&states).unwrap();
        assert_eq!(store.info(), [info[0].clone(), store.info()[1].clone()]);

        store.set_annoyances(false);
        assert!(store.load_notices().is_none());
    }

    #[test]
    fn parts_for_other_blockers_are_left_out() {
        for (condition, expected) in [
            ("env_firefox", true),
            ("env_chromium", false),
            ("!env_mobile", false),
            ("!cap_html_filtering", true),
            ("env_mobile && !ext_ubol", true),
            ("(adguard && !adguard_ext_safari) || env_firefox", true),
            ("(adguard || env_chromium) && env_firefox", false),
            ("!(env_firefox)", false),
            ("", false),
            (")(", false),
        ] {
            assert_eq!(holds(condition), expected, "{condition}");
        }
        let list = "! comment\na\n!#if env_chromium\nb\n!#if env_firefox\nc\n!#endif\n!#else\n\
                    d\r\n!#if env_mobile\ne\n!#endif\n!#endif\nf\n!#endif\n!#else\ng";
        assert_eq!(for_this_browser(list), "a\nd\ne\nf\ng\n");
    }

    /// The lists that a new installation starts with.
    #[test]
    fn bundled_lists_work_without_a_network() {
        /// Only for those who ask for them, and then they arrive at once.
        const DOWNLOADED: [&str; 2] = ["cookie-notices", "ubo-annoyances"];

        let directory = tempfile::tempdir().unwrap();
        let store = FilterStore::new(directory.path());
        store.set_annoyances(true);
        for source in &store.sources {
            let Some(text) = source.bundled_text() else {
                assert!(DOWNLOADED.contains(&source.name), "every other list is bundled");
                continue;
            };
            check_list(&text, source.min_rules).unwrap();
            source.address().unwrap();
        }
        let info = store.info();
        assert_eq!(info.len(), SOURCES.len());
        assert!(info.iter().all(|list| list.rules > 0 || DOWNLOADED.contains(&list.name)));
        assert!(info.iter().all(|list| list.updated_at.is_none()));

        let blocker = crate::ContentBlocker::new();
        blocker.install(store.load());
        blocker.install_notices(store.load_notices());
        assert!(cached_engine(&store.engine_path(), &[0; 32]).is_none(), "not for these lists");
        let blocks = |page: &str, kind, url: &str| {
            let page = Some(Url::parse(page).unwrap());
            let url = Url::parse(url).unwrap();
            let request = crate::RequestInfo { kind, page, ..crate::RequestInfo::document(url) };
            crate::RequestPolicy::evaluate(&crate::AdblockPolicy(blocker.clone()), &request)
                .is_some()
        };
        use crate::ResourceKind::{Fetch, Script};
        let (news, video) = ("https://www.news.example/", "https://m.youtube.com/watch?v=x");
        for ad in [
            "https://securepubads.g.doubleclick.net/tag/js/gpt.js",
            "https://www.google-analytics.com/analytics.js",
            "https://cdn.taboola.com/libtrc/loader.js",
        ] {
            assert!(blocks(news, Script, ad), "{ad}");
        }
        assert!(!blocks(news, Script, "https://cdn.jsdelivr.net/npm/vue"));
        // The compiled rules come back from the disk with their scripts.
        blocker.install(store.load());
        let sites = store.sources.iter().filter(|it| !it.annoyances).filter_map(|it| {
            let text = it.bundled_text()?;
            let line = text.lines().find(|line| line.contains("##+js(nowoif"))?;
            let site = line.split(['#', ',']).next()?.to_owned();
            Url::parse(&format!("https://{site}/")).ok()
        });
        let scripts: Vec<_> = sites.map(|site| blocker.scripts(&site)).collect();
        assert!(!scripts.is_empty() && scripts.iter().all(|it| it.contains("noWindowOpenIf(")));
        assert_eq!(blocker.scripts(&Url::parse(video).unwrap()), "");
        for needed in [
            "https://m.youtube.com/s/player/1234/player_ias.vflset/en_US/base.js",
            "https://m.youtube.com/youtubei/v1/player?prettyPrint=false",
            "https://m.youtube.com/youtubei/v1/next?prettyPrint=false",
            "https://m.youtube.com/youtubei/v1/browse?prettyPrint=false",
            "https://rr1---sn-4g5e.googlevideo.com/videoplayback?expire=1",
            "https://m.youtube.com/api/timedtext?v=x",
        ] {
            assert!(!blocks(video, Fetch, needed), "{needed}");
        }
        for unwanted in [
            "https://m.youtube.com/pagead/adview?ai=x",
            "https://googleads.g.doubleclick.net/pagead/id",
        ] {
            assert!(blocks(video, Fetch, unwanted), "{unwanted}");
        }
    }

    #[test]
    fn expiry_comes_from_the_list_and_has_a_default() {
        assert_eq!(expiry_hours("! Expires: 4 days (update frequency)\n"), 96);
        assert_eq!(expiry_hours("! Expires: 12 hours\n"), 12);
        assert_eq!(expiry_hours("! Expires: 400 days\n"), DEFAULT_EXPIRY_HOURS);
        assert_eq!(expiry_hours("||a^\n"), DEFAULT_EXPIRY_HOURS);
        let state = ListState { checked_at: 1000, expires_hours: 1, ..Default::default() };
        assert!(!state.is_due(1000) && !state.is_due(4599));
        assert!(state.is_due(4600) && state.is_due(999));
    }
}
