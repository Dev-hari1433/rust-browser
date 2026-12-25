//! Downloads filter lists, keeps them on disk and compiles them.
//!
//! The directory holds each list as text, `lists.json` with what is needed to ask
//! the server for changes, and `engine.dat` with the compiled rules, because parsing
//! the lists takes much longer than reading the result. Everything can be deleted at
//! any time; only the built-in rules are left then.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};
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

use crate::blocker::{BUILT_IN_RULES, COOKIE_NOTICE_RULES, engine_from_lists};
use crate::client::{HttpClient, HttpError, read_body};

const SOURCES: [Source; 3] = [
    Source::new("easylist", "https://easylist.to/easylist/easylist.txt"),
    Source::new("easyprivacy", "https://easylist.to/easylist/easyprivacy.txt"),
    Source {
        annoyances: true,
        ..Source::new("cookie-notices", "https://secure.fanboy.co.nz/fanboy-cookiemonster.txt")
    },
];

/// Limits a list as text, both on the wire and after decompression.
const MAX_LIST: usize = 20 * 1024 * 1024;
const MAX_ENGINE: usize = 100 * 1024 * 1024;
const MAX_STATES: usize = 64 * 1024;
const MAX_VALIDATOR: usize = 1024;
/// The real lists have tens of thousands; anything below this is not one of them.
const MIN_RULES: usize = 1000;
const HEADER_LINES: usize = 30;
const MAX_VERSION: usize = 60;
const DEFAULT_EXPIRY_HOURS: u16 = 4 * 24;
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(180);
/// Part of the cache key: change it when rules are compiled differently.
const ENGINE_VERSION: &[u8] = b"1";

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
    url: &'static str,
    /// Only used if the user also wants cookie notices gone.
    annoyances: bool,
}

impl Source {
    const fn new(name: &'static str, url: &'static str) -> Self {
        Self { name, url, annoyances: false }
    }
}

/// A list as the user can see it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ListInfo {
    pub name: &'static str,
    /// As the authors of the list write it, if they do.
    pub version: Option<String>,
    /// When the server last confirmed the list, in seconds since 1970. `None` if it
    /// was never downloaded.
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

#[derive(Debug)]
pub struct FilterStore {
    directory: PathBuf,
    sources: Vec<Source>,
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
            annoyances: AtomicBool::new(false),
            updating: tokio::sync::Mutex::default(),
            loading: Mutex::default(),
        }
    }

    /// Whether to use rules against cookie notices as well. The caller should then
    /// [`load`](Self::load) and install the rules again.
    pub fn set_annoyances(&self, wanted: bool) {
        self.annoyances.store(wanted, Ordering::Relaxed);
    }

    fn active(&self) -> Vec<&Source> {
        let annoyances = self.annoyances.load(Ordering::Relaxed);
        self.sources.iter().filter(|source| annoyances || !source.annoyances).collect()
    }

    /// The lists in use, whether or not they were downloaded yet.
    pub fn info(&self) -> Vec<ListInfo> {
        let states = self.read_states();
        self.active()
            .into_iter()
            .map(|source| {
                let state = states.get(source.name).filter(|_| self.list_path(source).is_file());
                // Older versions did not note these.
                let counted = state.filter(|state| state.rules == 0).and_then(|_| {
                    let text = String::from_utf8(read_file(&self.list_path(source), MAX_LIST)?);
                    text.ok().map(|text| (list_version(&text), rules(&text).count() as u64))
                });
                let known = state.map(|state| (state.version.clone(), state.rules));
                let (version, rules) = counted.or(known).unwrap_or_default();
                let updated_at = state.map(|state| state.checked_at);
                ListInfo { name: source.name, version, updated_at, rules }
            })
            .collect()
    }

    /// The rules from all stored lists and the built-in ones. Takes a while, so it
    /// must not run on a thread that has other things to do. Whatever is missing or
    /// damaged is left out.
    pub fn load(&self) -> Engine {
        let _loading = self.loading.lock().unwrap_or_else(PoisonError::into_inner);
        let states = self.read_states();
        let sources = self.active();
        let annoyances = sources.iter().any(|source| source.annoyances);
        let expected = engine_key(
            annoyances,
            sources.iter().map(|source| Some(states.get(source.name)?.sha256.as_str())),
        );
        if let Some(engine) = self.cached_engine(&expected) {
            return engine;
        }

        let lists: Vec<Option<String>> = sources
            .iter()
            .map(|source| String::from_utf8(read_file(&self.list_path(source), MAX_LIST)?).ok())
            .collect();
        // Describes what was really read, which an update may just have replaced.
        let digests: Vec<_> =
            lists.iter().map(|list| Some(digest(list.as_ref()?.as_bytes()))).collect();
        let key = engine_key(annoyances, digests.iter().map(Option::as_deref));
        let built_in = annoyances.then(|| COOKIE_NOTICE_RULES.to_owned());
        let engine = engine_from_lists(built_in.into_iter().chain(lists.into_iter().flatten()));

        let mut file = key.to_vec();
        file.extend(engine.serialize());
        if let Err(error) = write_atomically(&self.engine_path(), &file) {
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
        for source in self.active() {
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

        let url = Url::parse(source.url).map_err(|_| HttpError::Redirect)?;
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
            check_list(&text)?;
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

    fn cached_engine(&self, key: &[u8; 32]) -> Option<Engine> {
        let file = read_file(&self.engine_path(), MAX_ENGINE)?;
        let serialized = file.strip_prefix(key)?;
        let mut engine = Engine::default();
        match engine.deserialize(serialized) {
            Ok(()) => Some(engine),
            Err(error) => {
                tracing::warn!(?error, "ignoring a damaged filter cache");
                None
            }
        }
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

    fn engine_path(&self) -> PathBuf {
        self.directory.join("engine.dat")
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
fn engine_key<'a>(annoyances: bool, lists: impl Iterator<Item = Option<&'a str>>) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(ENGINE_VERSION);
    hasher.update(BUILT_IN_RULES);
    if annoyances {
        hasher.update(COOKIE_NOTICE_RULES);
    }
    for list in lists {
        hasher.update(b"\n");
        hasher.update(list.unwrap_or("none"));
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
fn check_list(text: &str) -> Result<(), FilterError> {
    if !text.trim_start_matches('\u{feff}').trim_start().starts_with(['[', '!']) {
        return Err(FilterError::NotAList("no filter list header"));
    }
    if rules(text).take(MIN_RULES).count() < MIN_RULES {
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
        let nothing = ListInfo { name: "a", version: None, updated_at: None, rules: 0 };
        assert_eq!(store.info(), [nothing]);

        store.update(&client(), false).await.unwrap();
        let info = store.info();
        assert_eq!(info.len(), 1);
        assert_eq!(info[0].version.as_deref(), Some("2024a"));
        assert_eq!(info[0].rules, MIN_RULES as u64 + 1);
        assert!(info[0].updated_at.is_some_and(|time| time > 0));
        let engine = store.load();
        assert!(blocks(&engine, "a.example") && !blocks(&engine, "b.example"));
        assert!(!blocks(&engine, "cdn.cookielaw.org"));

        store.set_annoyances(true);
        assert!(blocks(&store.load(), "cdn.cookielaw.org"), "built-in rules come first");
        assert!(store.update(&client(), false).await.unwrap().changed);
        assert!(blocks(&store.load(), "b.example"));
        assert_eq!(store.info().len(), 2);

        // As an older version left it.
        let mut states = store.read_states();
        states.get_mut("a").unwrap().rules = 0;
        store.write_states(&states).unwrap();
        assert_eq!(store.info(), [info[0].clone(), store.info()[1].clone()]);

        store.set_annoyances(false);
        assert!(!blocks(&store.load(), "cdn.cookielaw.org"));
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
