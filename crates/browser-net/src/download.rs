//! Fetches one file to disk, continuing an earlier attempt where possible.
//!
//! This is only the transport. The list of downloads, what is paused and what to
//! retry later are decided in `browser-core`.
//!
//! The part file is the single source of truth about how much has arrived: it only
//! ever holds a correct beginning of the file, so a download can be cancelled at
//! any moment by dropping the future.

use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use http::header::{
    ACCEPT_ENCODING, CONTENT_DISPOSITION, CONTENT_RANGE, CONTENT_TYPE, DATE, ETAG, HeaderMap,
    HeaderName, IF_RANGE, LAST_MODIFIED, RANGE,
};
use http::{HeaderValue, Response, StatusCode};
use http_body_util::BodyExt;
use hyper::body::{Body, Incoming};
use percent_encoding::percent_decode_str;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use url::Url;

use crate::client::{HttpClient, HttpError};

/// How long the server may stay silent before the connection is given up.
const HEAD_TIMEOUT: Duration = Duration::from_secs(60);
const STALL_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_FAILURES: u32 = 4;
const BACKOFF: Duration =
    if cfg!(test) { Duration::from_millis(5) } else { Duration::from_secs(1) };
/// After this much new data a connection counts as working again.
const REAL_PROGRESS: u64 = 1024 * 1024;
const PROGRESS_INTERVAL: Duration = Duration::from_millis(200);

const MAX_NAME_CHARACTERS: usize = 120;
/// File systems allow 255 bytes; this leaves room for a suffix like ` (2).part`.
const MAX_NAME_BYTES: usize = 220;
const MAX_EXTENSION: usize = 12;
const MAX_MIME: usize = 127;
const MAX_VALIDATOR: usize = 1024;

#[derive(Clone, Debug)]
pub struct Transfer {
    pub url: Url,
    /// Sent along, for example cookies and the referrer.
    pub headers: Vec<(HeaderName, HeaderValue)>,
    /// Where the data goes. Its directory must exist.
    pub part: PathBuf,
    /// The last one reported by [`Started`]; without it the download starts over.
    pub validator: Option<Validator>,
}

/// Tells whether the file on the server is still the same one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Validator {
    ETag(String),
    LastModified(String),
}

/// The server's answer was accepted. Reported again whenever `fetch` reconnects, so
/// `resumed_at` can go back to zero.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Started {
    pub file_name: String,
    pub mime: Option<String>,
    pub total: Option<u64>,
    pub resumed_at: u64,
    /// Store this with the part file to be able to resume.
    pub validator: Option<Validator>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Started(Started),
    /// Bytes in the part file, including those from earlier attempts.
    Progress {
        received: u64,
    },
}

#[derive(Debug, Error)]
pub enum DownloadError {
    #[error("the server answered {0}")]
    Status(StatusCode),
    #[error("the server redirected too often, or to an unusable address")]
    Redirect,
    #[error("could not connect: {0}")]
    Connection(String),
    #[error("the secure connection failed: {0}")]
    Tls(String),
    /// The part file is kept.
    #[error("the connection was lost: {0}")]
    Interrupted(String),
    #[error("there is not enough free space")]
    DiskFull,
    #[error("the file could not be written: {0}")]
    Disk(io::Error),
}

impl DownloadError {
    /// Whether trying again later may help without the user doing anything.
    pub fn is_retryable(&self) -> bool {
        match self {
            Self::Connection(_) | Self::Interrupted(_) => true,
            Self::Status(status) => {
                matches!(status.as_u16(), 408 | 425 | 429 | 500 | 502 | 503 | 504)
            }
            Self::Redirect | Self::Tls(_) | Self::DiskFull | Self::Disk(_) => false,
        }
    }
}

impl From<HttpError> for DownloadError {
    fn from(error: HttpError) -> Self {
        match error {
            HttpError::Status(status) => Self::Status(status),
            HttpError::Redirect => Self::Redirect,
            HttpError::Tls(reason) => Self::Tls(reason),
            error @ (HttpError::Connection(_) | HttpError::TooLarge) => {
                Self::Connection(error.to_string())
            }
        }
    }
}

impl From<io::Error> for DownloadError {
    fn from(error: io::Error) -> Self {
        match error.kind() {
            io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => Self::DiskFull,
            _ => Self::Disk(error),
        }
    }
}

impl Validator {
    /// Weak tags do not promise that every byte is the same.
    pub fn from_tag(tag: &str) -> Option<Self> {
        is_strong(tag).then(|| Self::ETag(tag.to_owned()))
    }

    fn from_headers(headers: &HeaderMap) -> Option<Self> {
        let text = |name| Some(headers.get(name)?.to_str().ok()?.trim().to_owned());
        if let Some(tag) = text(ETAG).filter(|tag| is_strong(tag)) {
            return Some(Self::ETag(tag));
        }
        // A file can change twice within the second a date stands for, so the date
        // only identifies it once that second is over (RFC 9110, 8.8.2.2).
        let modified = text(LAST_MODIFIED)?;
        let changed = httpdate::parse_http_date(&modified).ok()?;
        let now = httpdate::parse_http_date(&text(DATE)?).ok()?;
        (now.duration_since(changed).ok()? >= Duration::from_secs(1))
            .then_some(Self::LastModified(modified))
    }

    /// `None` if the server could not be asked with it.
    fn if_range(&self) -> Option<HeaderValue> {
        let value = match self {
            Self::ETag(tag) if !is_strong(tag) => return None,
            Self::ETag(value) | Self::LastModified(value) => value,
        };
        HeaderValue::from_str(value).ok()
    }

    /// Two different kinds say nothing about each other.
    fn contradicts(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::ETag(a), Self::ETag(b)) | (Self::LastModified(a), Self::LastModified(b)) => {
                a != b
            }
            _ => false,
        }
    }
}

/// Weak tags (`W/"…"`) allow the bytes to differ.
fn is_strong(tag: &str) -> bool {
    tag.len() >= 2 && tag.len() <= MAX_VALIDATOR && tag.starts_with('"') && tag.ends_with('"')
}

enum Outcome {
    Finished(u64),
    /// The server's idea of the file does not fit what is on disk.
    Mismatch(StatusCode),
}

/// Downloads into the part file and returns the size of the complete file.
///
/// A connection lost on the way is retried a few times. If the server cannot be
/// reached to begin with, that is reported at once. When the part file turns out
/// to be complete already, there is no [`Event::Started`].
pub async fn fetch(
    client: &HttpClient,
    transfer: &Transfer,
    mut on_event: impl FnMut(Event) + Send,
) -> Result<u64, DownloadError> {
    let mut validator = transfer.validator.clone();
    let mut accepted = false;
    let mut started_over = false;
    let mut failures = 0;
    let mut furthest = size_of(&transfer.part)?;
    loop {
        let result = attempt(client, transfer, &mut validator, |event| {
            accepted = true;
            on_event(event);
        })
        .await;
        let error = match result {
            Ok(Outcome::Finished(size)) => return Ok(size),
            Ok(Outcome::Mismatch(status)) if started_over => {
                return Err(DownloadError::Status(status));
            }
            Ok(Outcome::Mismatch(_)) => {
                started_over = true;
                validator = None;
                continue;
            }
            Err(error) => error,
        };

        let size = size_of(&transfer.part)?;
        if size >= furthest.saturating_add(REAL_PROGRESS) {
            failures = 0;
        }
        furthest = furthest.max(size);
        failures += 1;
        if !accepted || !error.is_retryable() || failures >= MAX_FAILURES {
            return Err(error);
        }
        tracing::debug!(failures, "a download was interrupted, trying again");
        tokio::time::sleep(BACKOFF * 2u32.pow(failures - 1)).await;
    }
}

async fn attempt(
    client: &HttpClient,
    transfer: &Transfer,
    validator: &mut Option<Validator>,
    mut on_event: impl FnMut(Event) + Send,
) -> Result<Outcome, DownloadError> {
    let existing = size_of(&transfer.part)?;
    let condition =
        validator.as_ref().filter(|_| existing > 0).and_then(|validator| validator.if_range());
    let offset = if condition.is_some() { existing } else { 0 };

    let ours = [RANGE, IF_RANGE, ACCEPT_ENCODING];
    let mut headers: Vec<_> =
        transfer.headers.iter().filter(|(name, _)| !ours.contains(name)).cloned().collect();
    // Compression would make sizes and ranges refer to something else than the file.
    headers.push((ACCEPT_ENCODING, HeaderValue::from_static("identity")));
    if let Some(condition) = condition {
        let range = HeaderValue::from_str(&format!("bytes={offset}-"));
        headers.push((RANGE, range.map_err(|error| DownloadError::Disk(io::Error::other(error)))?));
        headers.push((IF_RANGE, condition));
    }
    let answer =
        tokio::time::timeout(HEAD_TIMEOUT, client.get_with_address(&transfer.url, headers));
    let (url, response) = answer
        .await
        .map_err(|_| DownloadError::Connection("the server took too long to answer".into()))??;

    let status = response.status();
    let mismatch = || match offset {
        0 => Err(DownloadError::Status(status)),
        _ => Ok(Outcome::Mismatch(status)),
    };
    let current = Validator::from_headers(response.headers());
    let changed = match (&*validator, &current) {
        (Some(old), Some(new)) => old.contradicts(new),
        _ => false,
    };
    let range = response.headers().get(CONTENT_RANGE).and_then(|value| value.to_str().ok());
    let range = range.and_then(ContentRange::parse);
    let announced = response.body().size_hint().exact();
    // Where this response ends, and how large the file is.
    let (start, end, total) = match (status.as_u16(), range) {
        (200 | 203, _) => (0, announced, announced),
        (206, Some(ContentRange::Part { start, end, total }))
            if start == offset
                && !(changed && offset > 0)
                && announced.is_none_or(|length| length == end - start) =>
        {
            (start, Some(end), total)
        }
        (416, Some(ContentRange::Unsatisfied { total }))
            if offset > 0 && total == offset && !changed =>
        {
            on_event(Event::Progress { received: offset });
            return Ok(Outcome::Finished(offset));
        }
        (206 | 416, _) => return mismatch(),
        _ => return Err(DownloadError::Status(status)),
    };

    let mut file = OpenOptions::new().create(true).append(true).open(&transfer.part)?;
    if start == 0 {
        // Before the new validator is reported: it must never be stored together
        // with data from the previous version of the file.
        file.set_len(0)?;
        *validator = current;
    } else if current.is_some() {
        *validator = current;
    }
    on_event(Event::Started(Started {
        file_name: file_name(disposition(response.headers()).as_deref(), &url, mime(&response)),
        mime: mime(&response).map(str::to_ascii_lowercase),
        total,
        resumed_at: start,
        validator: validator.clone(),
    }));

    let mut progress = Progress { received: start, reported: start, at: Instant::now() };
    let result = receive(response, &mut file, end, &mut progress, &mut on_event).await;
    if progress.reported != progress.received {
        on_event(Event::Progress { received: progress.received });
    }
    if !result? {
        return mismatch();
    }
    if total.or(end).is_some_and(|size| progress.received < size) {
        return Err(DownloadError::Interrupted("the server stopped early".into()));
    }
    // Can take seconds. Nothing is written any more, so it may outlive a cancellation.
    tokio::task::spawn_blocking(move || file.sync_all()).await.map_err(io::Error::other)??;
    Ok(Outcome::Finished(progress.received))
}

struct Progress {
    received: u64,
    reported: u64,
    at: Instant,
}

/// Appends the body to the file. Returns false if it is longer than announced.
///
/// Writes directly instead of through `tokio::fs`: that would carry on in the
/// background after a cancellation, while a resumed download may already be
/// appending to the same file.
async fn receive(
    response: Response<Incoming>,
    file: &mut File,
    end: Option<u64>,
    progress: &mut Progress,
    on_event: &mut (impl FnMut(Event) + Send),
) -> Result<bool, DownloadError> {
    let mut body = response.into_body();
    loop {
        let frame = tokio::time::timeout(STALL_TIMEOUT, body.frame())
            .await
            .map_err(|_| DownloadError::Interrupted("the server stopped sending".into()))?;
        let data = match frame {
            None => return Ok(true),
            Some(Err(error)) => return Err(DownloadError::Interrupted(error.to_string())),
            Some(Ok(frame)) => frame.into_data().unwrap_or_default(),
        };
        let received = progress.received.saturating_add(data.len() as u64);
        if end.is_some_and(|end| received > end) {
            return Ok(false);
        }
        file.write_all(&data)?;
        progress.received = received;
        if progress.at.elapsed() >= PROGRESS_INTERVAL && progress.reported != received {
            progress.at = Instant::now();
            progress.reported = received;
            on_event(Event::Progress { received });
        }
    }
}

fn size_of(path: &Path) -> io::Result<u64> {
    match std::fs::metadata(path) {
        Ok(metadata) => Ok(metadata.len()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(0),
        Err(error) => Err(error),
    }
}

#[derive(Debug, PartialEq, Eq)]
enum ContentRange {
    /// `end` is exclusive, unlike in the header.
    Part {
        start: u64,
        end: u64,
        total: Option<u64>,
    },
    Unsatisfied {
        total: u64,
    },
}

impl ContentRange {
    fn parse(value: &str) -> Option<Self> {
        let (unit, value) = value.trim().split_once(' ')?;
        if !unit.eq_ignore_ascii_case("bytes") {
            return None;
        }
        let (range, total) = value.trim().split_once('/')?;
        let total = match total {
            "*" => None,
            total => Some(total.parse().ok()?),
        };
        if range == "*" {
            return Some(Self::Unsatisfied { total: total? });
        }
        let (first, last) = range.split_once('-')?;
        let (start, last): (u64, u64) = (first.parse().ok()?, last.parse().ok()?);
        let end = last.checked_add(1)?;
        (start < end && total.is_none_or(|total| end <= total)).then_some(Self::Part {
            start,
            end,
            total,
        })
    }
}

/// The media type without parameters.
fn mime(response: &Response<Incoming>) -> Option<&str> {
    essence(response.headers().get(CONTENT_TYPE)?.to_str().ok()?)
}

fn essence(mime: &str) -> Option<&str> {
    let essence = mime.split(';').next()?.trim();
    let valid = essence.len() <= MAX_MIME
        && essence.contains('/')
        && essence.bytes().all(|byte| byte.is_ascii_graphic());
    valid.then_some(essence)
}

/// Many servers send raw UTF-8, and some Latin-1, although neither is allowed.
fn disposition(headers: &HeaderMap) -> Option<String> {
    let bytes = headers.get(CONTENT_DISPOSITION)?.as_bytes();
    Some(match std::str::from_utf8(bytes) {
        Ok(text) => text.to_owned(),
        Err(_) => latin1(bytes),
    })
}

fn latin1(bytes: &[u8]) -> String {
    bytes.iter().copied().map(char::from).collect()
}

/// Chooses a name that is safe to create in the downloads folder.
/// `url` is the address after redirects.
pub fn file_name(disposition: Option<&str>, url: &Url, mime: Option<&str>) -> String {
    let from_url = || {
        let segment = url.path_segments()?.rfind(|segment| !segment.is_empty())?;
        sanitise(&percent_decode_str(segment).decode_utf8_lossy())
    };
    let mut name = disposition
        .and_then(|value| {
            let parameters = parameters(value);
            let find = |wanted: &str| {
                parameters.iter().find(|(name, _)| name == wanted).map(|(_, value)| value)
            };
            find("filename*")
                .and_then(|value| sanitise(&decode_extended(value)?))
                .or_else(|| find("filename").and_then(|value| sanitise(value)))
        })
        .or_else(from_url)
        .unwrap_or_else(|| "download".to_owned());
    if split_extension(&name).1.is_empty()
        && let Some(extension) = mime.and_then(essence).and_then(extension_for)
    {
        name.push('.');
        name.push_str(extension);
    }
    shorten(&name)
}

/// The name that the user typed, as far as it can be used.
pub fn chosen_name(typed: &str) -> Option<String> {
    sanitise(typed).map(|name| shorten(&name))
}

/// The parameters of a `Content-Disposition` header, names in lower case.
fn parameters(header: &str) -> Vec<(String, String)> {
    let mut parts = vec![String::new()];
    let mut quoted = false;
    let mut characters = header.chars().peekable();
    while let Some(character) = characters.next() {
        match character {
            '"' => quoted = !quoted,
            // Only these can be escaped in practice: some servers send Windows paths.
            '\\' if quoted && matches!(characters.peek(), Some('"' | '\\')) => {
                if let (Some(part), Some(next)) = (parts.last_mut(), characters.next()) {
                    part.push(next);
                }
            }
            ';' if !quoted => parts.push(String::new()),
            _ => {
                if let Some(part) = parts.last_mut() {
                    part.push(character);
                }
            }
        }
    }
    parts
        .iter()
        .filter_map(|part| part.split_once('='))
        .map(|(name, value)| (name.trim().to_ascii_lowercase(), value.trim().to_owned()))
        .collect()
}

/// `UTF-8'en'na%C3%AFve.txt` (RFC 5987).
fn decode_extended(value: &str) -> Option<String> {
    let (charset, rest) = value.split_once('\'')?;
    let (_language, encoded) = rest.split_once('\'')?;
    let bytes: Vec<u8> = percent_decode_str(encoded).collect();
    if charset.eq_ignore_ascii_case("utf-8") {
        String::from_utf8(bytes).ok()
    } else if charset.eq_ignore_ascii_case("iso-8859-1") {
        Some(latin1(&bytes))
    } else {
        None
    }
}

/// Characters that do not show, or that reorder the text around them so that
/// `exe.gpj` can look like `jpg.exe`.
pub(crate) fn is_invisible(character: char) -> bool {
    character.is_control()
        || matches!(
            character,
            '\u{ad}'
                | '\u{61c}'
                | '\u{200b}'..='\u{200f}'
                | '\u{2028}'..='\u{202e}'
                | '\u{2060}'..='\u{206f}'
                | '\u{feff}'
        )
}

/// `None` if nothing usable is left.
fn sanitise(name: &str) -> Option<String> {
    let visible: String = name.chars().filter(|character| !is_invisible(*character)).collect();
    let name: String = visible
        .rsplit(['/', '\\'])
        .next()?
        .chars()
        .map(|character| if r#"<>:"|?*"#.contains(character) { '_' } else { character })
        .collect();
    let edge = |character: char| character == '.' || character.is_whitespace();
    let name = name.trim_matches(edge);
    (!name.is_empty()).then(|| name.to_owned())
}

/// Splits off an extension with its dot, if the name has something like one:
/// the `2` of `version 1.2` is not.
fn split_extension(name: &str) -> (&str, &str) {
    let Some(dot) = name.rfind('.').filter(|dot| *dot > 0) else {
        return (name, "");
    };
    let (stem, extension) = name.split_at(dot);
    let characters = extension.trim_start_matches('.').as_bytes();
    let plausible = characters.len() <= MAX_EXTENSION
        && characters.iter().all(u8::is_ascii_alphanumeric)
        && characters.iter().any(u8::is_ascii_alphabetic);
    if plausible { (stem, extension) } else { (name, "") }
}

fn shorten(name: &str) -> String {
    let (stem, extension) = split_extension(name);
    // Extensions are ASCII, so bytes and characters are the same.
    let mut bytes = extension.len();
    let kept: String = stem
        .chars()
        .take(MAX_NAME_CHARACTERS - extension.len())
        .take_while(|character| {
            bytes += character.len_utf8();
            bytes <= MAX_NAME_BYTES
        })
        .collect();
    let kept = if kept.len() < stem.len() { kept.trim_end() } else { &kept };
    format!("{kept}{extension}")
}

fn extension_for(mime: &str) -> Option<&'static str> {
    Some(match mime.to_ascii_lowercase().as_str() {
        "application/epub+zip" => "epub",
        "application/gzip" | "application/x-gzip" => "gz",
        "application/json" => "json",
        "application/msword" => "doc",
        "application/pdf" => "pdf",
        "application/vnd.android.package-archive" => "apk",
        "application/vnd.ms-excel" => "xls",
        "application/vnd.ms-powerpoint" => "ppt",
        "application/vnd.openxmlformats-officedocument.presentationml.presentation" => "pptx",
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet" => "xlsx",
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document" => "docx",
        "application/x-7z-compressed" => "7z",
        "application/xml" | "text/xml" => "xml",
        "application/zip" | "application/x-zip-compressed" => "zip",
        "audio/flac" => "flac",
        "audio/mp4" => "m4a",
        "audio/mpeg" => "mp3",
        "audio/ogg" => "ogg",
        "audio/wav" | "audio/x-wav" => "wav",
        "image/avif" => "avif",
        "image/gif" => "gif",
        "image/jpeg" => "jpg",
        "image/png" => "png",
        "image/svg+xml" => "svg",
        "image/webp" => "webp",
        "text/calendar" => "ics",
        "text/css" => "css",
        "text/csv" => "csv",
        "text/html" => "html",
        "text/javascript" | "application/javascript" => "js",
        "text/plain" => "txt",
        "video/mp4" => "mp4",
        "video/quicktime" => "mov",
        "video/webm" => "webm",
        "video/x-matroska" => "mkv",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use super::*;
    use crate::testing::{TlsServer, client, http_server};

    const FILE: &[u8] = b"0123456789abcdefghij";
    const DATE_LINE: &str = "Date: Wed, 02 Jan 2030 00:00:00 GMT\r\n";
    const MODIFIED: &str = "Tue, 01 Jan 2030 00:00:00 GMT";

    /// One scripted answer; the connection closes afterwards.
    #[derive(Clone)]
    struct Reply {
        head: String,
        body: Vec<u8>,
        /// Keep the connection open without sending the rest.
        hang: bool,
    }

    fn reply(status: u16, headers: &str, length: usize, body: &[u8]) -> Reply {
        let head = format!(
            "HTTP/1.1 {status} X\r\nContent-Length: {length}\r\nConnection: close\r\n{headers}\r\n"
        );
        Reply { head, body: body.to_vec(), hang: false }
    }

    fn part_of(start: usize, headers: &str) -> Reply {
        let range = format!("Content-Range: bytes {start}-19/20\r\n{headers}");
        reply(206, &range, 20 - start, &FILE[start..])
    }

    struct Server {
        url: Url,
        requests: Arc<Mutex<Vec<String>>>,
        folder: tempfile::TempDir,
        events: Vec<Event>,
    }

    impl Server {
        /// Gives the replies in order, and the last one for ever.
        async fn start<const N: usize>(replies: [Reply; N]) -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let url = format!("http://{}/dir/file.bin", listener.local_addr().unwrap());
            let requests = Arc::new(Mutex::new(Vec::new()));
            let log = requests.clone();
            tokio::spawn(async move {
                let mut held = Vec::new();
                for index in 0.. {
                    let (mut stream, _) = listener.accept().await.unwrap();
                    let mut request = Vec::new();
                    while !request.ends_with(b"\r\n\r\n") {
                        request.push(stream.read_u8().await.unwrap());
                    }
                    let request = String::from_utf8(request).unwrap().to_ascii_lowercase();
                    log.lock().unwrap().push(request);
                    let reply = &replies[index.min(N - 1)];
                    stream.write_all(reply.head.as_bytes()).await.unwrap();
                    stream.write_all(&reply.body).await.unwrap();
                    if reply.hang {
                        held.push(stream);
                    }
                }
            });
            let folder = tempfile::tempdir().unwrap();
            Self { url: url.parse().unwrap(), requests, folder, events: Vec::new() }
        }

        fn part(&self) -> PathBuf {
            self.folder.path().join("file.part")
        }

        fn transfer(&self, validator: Option<Validator>) -> Transfer {
            let headers = vec![
                (http::header::COOKIE, HeaderValue::from_static("a=b")),
                (RANGE, HeaderValue::from_static("bytes=1-2")),
            ];
            Transfer { url: self.url.clone(), headers, part: self.part(), validator }
        }

        async fn fetch(&mut self, validator: Option<Validator>) -> Result<u64, DownloadError> {
            let transfer = self.transfer(validator);
            fetch(&client(), &transfer, |event| self.events.push(event)).await
        }

        /// Fetches with an earlier part file and expects the complete file.
        async fn resume(&mut self, part: &[u8], validator: Option<Validator>) {
            std::fs::write(self.part(), part).unwrap();
            assert_eq!(self.fetch(validator).await.unwrap(), 20);
            self.expect_file();
        }

        fn expect_file(&self) {
            assert_eq!(std::fs::read(self.part()).unwrap(), FILE);
            assert_eq!(self.events.last(), Some(&Event::Progress { received: 20 }));
        }

        fn request(&self, index: usize) -> String {
            self.requests.lock().unwrap()[index].clone()
        }

        fn count(&self) -> usize {
            self.requests.lock().unwrap().len()
        }

        fn started(&self) -> Vec<Started> {
            let started = self.events.iter().filter_map(|event| match event {
                Event::Started(started) => Some(started.clone()),
                Event::Progress { .. } => None,
            });
            started.collect()
        }
    }

    fn etag(tag: &str) -> Option<Validator> {
        Some(Validator::ETag(tag.to_owned()))
    }

    #[tokio::test]
    async fn a_whole_file_is_downloaded() {
        let headers = "ETag: \"v1\"\r\nContent-Type: Image/PNG; x=y\r\n\
                       Content-Disposition: attachment; filename=\"a picture\"\r\n";
        let mut server = Server::start([reply(200, headers, 20, FILE)]).await;
        assert_eq!(server.fetch(None).await.unwrap(), 20);
        server.expect_file();
        let expected = Started {
            file_name: "a picture.png".into(),
            mime: Some("image/png".into()),
            total: Some(20),
            resumed_at: 0,
            validator: etag("\"v1\""),
        };
        assert_eq!(server.started(), [expected]);
        let request = server.request(0);
        assert!(request.contains("accept-encoding: identity\r\n"));
        assert!(request.contains("cookie: a=b\r\n"));
        assert!(!request.contains("range:"), "the caller cannot ask for a range");
    }

    /// Also shows that the future can move between threads.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_large_file_is_downloaded_with_few_events() {
        let content = bytes::Bytes::from(vec![7; 20 * 1024 * 1024]);
        let body = content.clone();
        let url = http_server(move |_| {
            let response = Response::new(http_body_util::Full::new(body.clone()));
            async { response }
        })
        .await;
        let folder = tempfile::tempdir().unwrap();
        let part = folder.path().join("large.part");
        let transfer = Transfer { url, headers: Vec::new(), part: part.clone(), validator: None };
        let task = tokio::spawn(async move {
            let (begin, mut events) = (Instant::now(), 0);
            let size = fetch(&client(), &transfer, |_| events += 1).await.unwrap();
            (size, events, begin.elapsed())
        });
        let (size, events, elapsed) = task.await.unwrap();
        assert_eq!(size, content.len() as u64);
        assert!(events <= 2 + elapsed.as_millis() / PROGRESS_INTERVAL.as_millis());
        assert!(std::fs::read(part).unwrap() == content);
    }

    #[tokio::test]
    async fn a_matching_etag_resumes() {
        let mut server = Server::start([part_of(8, "ETag: \"v1\"\r\n")]).await;
        server.resume(&FILE[..8], etag("\"v1\"")).await;
        assert!(server.request(0).contains("\r\nrange: bytes=8-\r\n"));
        assert!(server.request(0).contains("\r\nif-range: \"v1\"\r\n"));
        assert_eq!(server.started()[0].resumed_at, 8);
        assert_eq!(server.started()[0].total, Some(20));
    }

    #[tokio::test]
    async fn a_changed_file_or_a_server_without_ranges_starts_over() {
        let mut server = Server::start([reply(200, "ETag: \"v2\"\r\n", 20, FILE)]).await;
        server.resume(b"old data that is longer than the new file", etag("\"v1\"")).await;
        assert_eq!(server.started()[0].resumed_at, 0);
        assert_eq!(server.started()[0].validator, etag("\"v2\""));
        assert_eq!(server.count(), 1);
    }

    #[tokio::test]
    async fn last_modified_resumes_unless_it_is_too_recent() {
        let headers = format!("Last-Modified: {MODIFIED}\r\n{DATE_LINE}");
        let validator = Some(Validator::LastModified(MODIFIED.into()));
        let mut server =
            Server::start([reply(200, &headers, 20, &FILE[..5]), part_of(5, &headers)]).await;
        assert_eq!(server.fetch(None).await.unwrap(), 20);
        server.expect_file();
        assert_eq!(server.started()[0].validator, validator);
        let expected = format!("if-range: {}\r\n", MODIFIED.to_ascii_lowercase());
        assert!(server.request(1).contains(&expected));

        let mut headers = HeaderMap::new();
        headers.insert(LAST_MODIFIED, HeaderValue::from_static(MODIFIED));
        assert_eq!(Validator::from_headers(&headers), None);
        headers.insert(DATE, HeaderValue::from_static(MODIFIED));
        assert_eq!(Validator::from_headers(&headers), None);
    }

    #[tokio::test]
    async fn weak_or_missing_validators_are_not_used_to_resume() {
        for validator in [None, etag("W/\"v1\""), etag("\"a\r\nb\"")] {
            let mut server = Server::start([reply(200, "ETag: W/\"v1\"\r\n", 20, FILE)]).await;
            server.resume(&FILE[..8], validator).await;
            assert!(!server.request(0).contains("range:"));
            assert_eq!(server.started()[0].validator, None);
        }
    }

    #[tokio::test]
    async fn an_unsatisfiable_range_means_finished_or_changed() {
        let complete = reply(416, "Content-Range: bytes */20\r\n", 0, b"");
        let mut server = Server::start([complete.clone()]).await;
        server.resume(FILE, etag("\"v1\"")).await;
        assert_eq!(server.count(), 1);
        assert!(server.started().is_empty());

        let mut server = Server::start([complete.clone(), reply(200, "", 20, FILE)]).await;
        server.resume(&[0; 30], etag("\"v1\"")).await;
        assert!(!server.request(1).contains("range:"));

        let mut server = Server::start([complete]).await;
        std::fs::write(server.part(), [0; 30]).unwrap();
        let error = server.fetch(etag("\"v1\"")).await.unwrap_err();
        assert!(matches!(error, DownloadError::Status(StatusCode::RANGE_NOT_SATISFIABLE)));
        assert_eq!(server.count(), 2, "starts over only once");
    }

    #[tokio::test]
    async fn inconsistent_ranges_start_over() {
        let whole = reply(200, "", 20, FILE);
        for wrong in [
            part_of(7, ""),
            part_of(8, "ETag: \"v2\"\r\n"),
            reply(206, "", 12, &FILE[8..]),
            reply(206, "Content-Range: bytes 8-19/15\r\n", 12, &FILE[8..]),
            reply(206, "Content-Range: bytes 8-18/20\r\n", 12, &FILE[8..]),
        ] {
            let mut server = Server::start([wrong, whole.clone()]).await;
            server.resume(&FILE[..8], etag("\"v1\"")).await;
            assert_eq!(server.count(), 2);
            assert!(!server.request(1).contains("range:"));
        }
    }

    #[tokio::test]
    async fn a_short_body_is_continued() {
        let tag = "ETag: \"v1\"\r\n";
        let short = Reply { body: FILE[5..9].to_vec(), ..part_of(5, tag) };
        let mut server =
            Server::start([reply(200, tag, 20, &FILE[..5]), short, part_of(9, tag)]).await;
        assert_eq!(server.fetch(None).await.unwrap(), 20);
        server.expect_file();
        assert!(server.request(1).contains("range: bytes=5-\r\n"));
        assert!(server.request(2).contains("range: bytes=9-\r\n"));
    }

    #[tokio::test]
    async fn without_a_validator_a_short_body_is_downloaded_again() {
        let mut server =
            Server::start([reply(200, "", 20, &FILE[..5]), reply(200, "", 20, FILE)]).await;
        assert_eq!(server.fetch(None).await.unwrap(), 20);
        server.expect_file();
        assert!(!server.request(1).contains("range:"));
    }

    #[tokio::test]
    async fn retries_end_and_keep_the_part_file() {
        let mut server = Server::start([reply(200, "", 20, &FILE[..5])]).await;
        let error = server.fetch(None).await.unwrap_err();
        assert!(matches!(error, DownloadError::Interrupted(_)) && error.is_retryable());
        assert_eq!(server.count(), MAX_FAILURES as usize);
        assert_eq!(std::fs::read(server.part()).unwrap(), &FILE[..5]);
    }

    #[tokio::test]
    async fn a_cancelled_download_can_be_resumed() {
        let tag = "ETag: \"v1\"\r\n";
        let hanging = Reply { hang: true, ..reply(200, tag, 20, &FILE[..6]) };
        let mut server = Server::start([hanging, part_of(6, tag)]).await;
        let part = server.part();
        let arrived = async {
            while size_of(&part).unwrap() < 6 {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        };
        tokio::select! {
            _ = server.fetch(None) => panic!("the server never finishes"),
            () = arrived => {}
        }
        let validator = server.started()[0].validator.clone();
        assert_eq!(server.fetch(validator).await.unwrap(), 20);
        server.expect_file();
        assert!(server.request(1).contains("range: bytes=6-\r\n"));
    }

    #[tokio::test]
    async fn redirects_are_followed_and_name_the_file() {
        let to = "Location: /other/final%20name.txt\r\n";
        let mut server = Server::start([reply(302, to, 0, b""), reply(200, "", 20, FILE)]).await;
        assert_eq!(server.fetch(None).await.unwrap(), 20);
        assert_eq!(server.started()[0].file_name, "final name.txt");
        assert!(server.request(1).starts_with("get /other/final%20name.txt "));
    }

    #[tokio::test]
    async fn errors_are_told_apart() {
        for (status, retryable) in [(404, false), (503, true), (204, false)] {
            let mut server = Server::start([reply(status, "", 0, b"")]).await;
            std::fs::write(server.part(), b"kept").unwrap();
            let error = server.fetch(None).await.unwrap_err();
            assert!(matches!(error, DownloadError::Status(code) if code == status));
            assert_eq!(error.is_retryable(), retryable);
            assert_eq!(server.count(), 1);
            assert_eq!(std::fs::read(server.part()).unwrap(), b"kept");
        }

        let mut server = Server::start([reply(200, "", 20, FILE)]).await;
        let mut transfer = server.transfer(None);
        transfer.part = server.folder.path().join("missing/file.part");
        let error = fetch(&client(), &transfer, |_| {}).await.unwrap_err();
        assert!(matches!(error, DownloadError::Disk(_)) && !error.is_retryable());
        let full = DownloadError::from(io::Error::from(io::ErrorKind::StorageFull));
        assert!(matches!(full, DownloadError::DiskFull));

        server.url = "http://127.0.0.1:1/".parse().unwrap();
        let error = server.fetch(None).await.unwrap_err();
        assert!(matches!(error, DownloadError::Connection(_)) && error.is_retryable());

        let tls = TlsServer::start(|_| async { Response::default() }).await;
        server.url = format!("https://localhost:{}/", tls.port).parse().unwrap();
        let error = server.fetch(None).await.unwrap_err();
        assert!(matches!(error, DownloadError::Tls(_)) && !error.is_retryable(), "{error:?}");
    }

    #[test]
    fn names_come_from_the_header_then_the_address() {
        let url = "https://site.test/a/r%C3%A9sum%C3%A9.pdf?x=/y.exe".parse().unwrap();
        for (disposition, expected) in [
            (Some("attachment"), "résumé.pdf"),
            (Some("attachment; filename=plain.txt"), "plain.txt"),
            (Some(r#"attachment; FileName = "a; \"b\".txt" ; size=3"#), "a; _b_.txt"),
            (
                Some("attachment; filename=x.txt; filename*=UTF-8''%E2%82%AC%20rates.txt"),
                "€ rates.txt",
            ),
            (Some("attachment; filename*=iso-8859-1'en'%A3.txt"), "£.txt"),
            (Some("attachment; filename=x.txt; filename*=UTF-8''%FF.txt"), "x.txt"),
            (Some("attachment; filename=x.txt; filename*=nonsense"), "x.txt"),
            (Some("attachment; filename=\"\""), "résumé.pdf"),
            (None, "résumé.pdf"),
        ] {
            assert_eq!(file_name(disposition, &url, None), expected, "{disposition:?}");
        }
        let name = |url: &str, mime| file_name(None, &url.parse().unwrap(), mime);
        assert_eq!(name("https://site.test/", Some("application/pdf; a=b")), "download.pdf");
        assert_eq!(name("https://site.test/get/", Some("image/jpeg")), "get.jpg");
        assert_eq!(name("https://site.test/v1.2", Some("application/zip")), "v1.2.zip");
        assert_eq!(name("https://site.test/file", Some("application/octet-stream")), "file");
        assert_eq!(name("data:text/plain,hello", Some("text/plain")), "download.txt");
    }

    #[test]
    fn hostile_names_are_made_harmless() {
        let url = "https://site.test/".parse().unwrap();
        for (name, expected) in [
            ("../../etc/passwd", "passwd"),
            (r"C:\Windows\evil.exe", "evil.exe"),
            ("..", "download"),
            ("/", "download"),
            (".bashrc", "bashrc"),
            ("a\0b\nc\u{7f}.txt", "abc.txt"),
            ("photo\u{202e}gpj.exe", "photogpj.exe"),
            ("a<b>c:d|e?f*.txt. ", "a_b_c_d_e_f_.txt"),
        ] {
            let header = format!("attachment; filename=\"{name}\"");
            assert_eq!(file_name(Some(&header), &url, None), expected, "{name:?}");
        }
        let encoded = "attachment; filename*=UTF-8''..%2F..%2F.%00hidden%0A.txt";
        assert_eq!(file_name(Some(encoded), &url, None), "hidden.txt");
        let encoded = "https://site.test/x/..%2f..%5csecret.txt".parse().unwrap();
        assert_eq!(file_name(None, &encoded, None), "secret.txt");
    }

    #[test]
    fn long_names_keep_their_extension() {
        let url = "https://site.test/".parse().unwrap();
        for letter in ["x", "漢", "😀"] {
            let header = format!("attachment; filename=\"{}.tar\"", letter.repeat(300));
            let name = file_name(Some(&header), &url, None);
            assert!(name.ends_with(".tar"));
            assert!(name.chars().count() <= MAX_NAME_CHARACTERS && name.len() <= MAX_NAME_BYTES);
        }
        let header = format!("attachment; filename=\"{}\"", "x".repeat(300));
        let name = file_name(Some(&header), &url, Some("application/pdf"));
        assert_eq!(name.len(), MAX_NAME_CHARACTERS);
        assert!(name.ends_with("x.pdf"));
    }

    #[test]
    fn content_ranges_are_checked() {
        let part = ContentRange::Part { start: 5, end: 10, total: None };
        assert_eq!(ContentRange::parse("bytes 5-9/*"), Some(part));
        for wrong in [
            "bytes 9-5/20",
            "bytes 5-9/9",
            "bytes */*",
            "items 5-9/20",
            "5-9/20",
            "bytes 0-18446744073709551615/*",
        ] {
            assert_eq!(ContentRange::parse(wrong), None, "{wrong}");
        }
    }
}
