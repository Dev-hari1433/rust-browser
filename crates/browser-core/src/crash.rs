//! What is left after a crash: a report without personal data, and enough memory of
//! recent starts to not run into the same crash forever.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use std::{fs, io};

use serde::{Deserialize, Serialize};

use crate::persist::write_atomically;

const MAX_REPORTS: usize = 10;
const MAX_SUMMARY: usize = 500;
const MAX_DETAILS: usize = 16 * 1024;
const MAX_FILE: u64 = 64 * 1024;
/// After this many crashes in a row, whatever was open must not open by itself.
const CRASH_LOOP: u32 = 2;

/// Something went wrong badly enough to end the browser or a part of it. Stays on
/// this device unless the user shares it.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct CrashReport {
    /// Milliseconds since 1970.
    pub at: i64,
    /// Which part failed, such as `rust` or `android`.
    pub source: String,
    pub version: String,
    pub summary: String,
    /// Where it happened, one frame per line.
    pub details: String,
}

/// The reports in a directory.
#[derive(Clone, Debug)]
pub struct CrashReports {
    directory: PathBuf,
    version: String,
}

impl CrashReports {
    pub fn new(directory: impl Into<PathBuf>, version: impl Into<String>) -> Self {
        Self { directory: directory.into(), version: version.into() }
    }

    /// Writes a report, without anything in it that looks personal. Works in a panic
    /// hook: it needs nothing but the file system.
    pub fn write(&self, source: &str, summary: &str, details: &str) -> io::Result<()> {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
        let at = i64::try_from(now.as_millis()).unwrap_or(i64::MAX);
        let report = CrashReport {
            at,
            source: source.to_owned(),
            version: self.version.clone(),
            summary: sanitize(summary, MAX_SUMMARY),
            details: sanitize(details, MAX_DETAILS),
        };
        // Two threads can panic within a millisecond, and both are worth knowing.
        let path = (0..100)
            .map(|number| self.directory.join(format!("{at:015}-{number:02}.json")))
            .find(|path| !path.exists())
            .ok_or_else(|| io::Error::other("too many reports at once"))?;
        write_atomically(&path, &serde_json::to_vec_pretty(&report)?)?;
        for old in self.files().into_iter().skip(MAX_REPORTS) {
            fs::remove_file(old)?;
        }
        Ok(())
    }

    /// The latest first. Whatever cannot be read is left out.
    pub fn list(&self) -> Vec<CrashReport> {
        self.files()
            .into_iter()
            .filter(|path| path.metadata().is_ok_and(|metadata| metadata.len() <= MAX_FILE))
            .filter_map(|path| serde_json::from_slice(&fs::read(path).ok()?).ok())
            .collect()
    }

    pub fn clear(&self) -> io::Result<()> {
        self.files().into_iter().try_for_each(fs::remove_file)
    }

    fn files(&self) -> Vec<PathBuf> {
        let Ok(entries) = fs::read_dir(&self.directory) else { return Vec::new() };
        let mut files: Vec<_> = entries
            .filter_map(|entry| Some(entry.ok()?.path()))
            .filter(|path| path.extension().is_some_and(|extension| extension == "json"))
            .collect();
        files.sort_unstable_by(|a, b| b.cmp(a));
        files
    }
}

/// Replaces addresses, paths, numbers of devices and accounts, and anything quoted,
/// which is where messages put what a page or person wrote.
pub fn sanitize(text: &str, limit: usize) -> String {
    let mut clean = String::new();
    for line in text.lines() {
        if !clean.is_empty() {
            clean.push('\n');
        }
        let mut quote = None;
        for (index, word) in line.split(' ').enumerate() {
            if index > 0 && quote.is_none() {
                clean.push(' ');
            }
            quote = sanitize_word(word, quote, &mut clean);
        }
        if clean.len() >= limit {
            break;
        }
    }
    let end = (0..=limit.min(clean.len())).rfind(|end| clean.is_char_boundary(*end));
    clean.truncate(end.unwrap_or(0));
    clean
}

/// Appends what may stay of a word. `quote` is the quotation mark it is within; the
/// result is the one that the next word is within.
fn sanitize_word(word: &str, quote: Option<char>, clean: &mut String) -> Option<char> {
    if let Some(mark) = quote {
        return match word.find(mark) {
            Some(end) => {
                clean.push(mark);
                sanitize_word(word.get(end + mark.len_utf8()..).unwrap_or_default(), None, clean)
            }
            None => quote,
        };
    }
    let opening = word.char_indices().find(|(_, character)| matches!(character, '"' | '`'));
    if let Some((start, mark)) = opening {
        let (before, after) = word.split_at(start);
        clean.push_str(&sanitize_token(before));
        clean.push(mark);
        clean.push('…');
        return sanitize_word(after.get(mark.len_utf8()..).unwrap_or_default(), Some(mark), clean);
    }
    clean.push_str(&sanitize_token(word));
    None
}

fn sanitize_token(word: &str) -> String {
    let digits = word.chars().filter(char::is_ascii_digit).count();
    let is_address = word.contains("://")
        || word.contains("www.")
        || ["data:", "blob:", "about:", "content:", "file:"]
            .iter()
            .any(|scheme| word.contains(scheme));
    let is_numeric =
        word.chars().all(|c| c.is_ascii_hexdigit() || matches!(c, '.' | ':' | '[' | ']'));
    if is_address {
        "<address>".to_owned()
    } else if word.contains('@') && word.contains('.') && !word.contains('$') {
        "<email>".to_owned()
    } else if is_numeric && (word.matches('.').count() == 3 || word.matches(':').count() > 1) {
        "<ip>".to_owned()
    } else if digits >= 9 && !word.starts_with("0x") {
        "<number>".to_owned()
    } else if looks_like_host(word) {
        "<host>".to_owned()
    } else if let Some(start) = word.find('/').filter(|_| word.matches('/').count() > 1) {
        // Paths in our own source are harmless and useful; only their end is kept.
        let name = word.rsplit('/').next().unwrap_or_default();
        format!("{}…/{name}", word.get(..start).unwrap_or_default())
    } else {
        word.to_owned()
    }
}

/// Class and file names have dots too, but not one of the common endings.
fn looks_like_host(word: &str) -> bool {
    let word = word.trim_matches(|c: char| !c.is_ascii_alphanumeric());
    let host = word.split([':', '/']).next().unwrap_or_default();
    let Some((name, ending)) = host.rsplit_once('.') else { return false };
    let is_common = ["com", "org", "net", "edu", "gov", "info", "example", "dev", "app"];
    // `com.example.app.Main` is a class, `example.com` is not.
    !name.is_empty()
        && !["com", "org", "net", "io", "java", "kotlin", "android", "androidx"]
            .iter()
            .any(|start| host.split('.').next() == Some(start))
        && is_common.contains(&ending)
}

/// Notices when the browser keeps dying right after its start.
#[derive(Debug)]
pub struct LaunchGuard {
    path: PathBuf,
    /// Starts in a row, this one included, that did not end well so far.
    failed: u32,
    crashed_before: u32,
}

impl LaunchGuard {
    /// Call this once per start, before anything that could crash.
    pub fn begin(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let crashed_before = read_count(&path);
        let mut guard = Self { path, failed: crashed_before, crashed_before };
        guard.set(crashed_before.saturating_add(1));
        guard
    }

    /// Whether to open the start page instead of what was open last.
    pub fn is_crash_loop(&self) -> bool {
        self.crashed_before >= CRASH_LOOP
    }

    /// Call this when the app leaves the screen: the system may end it from now on,
    /// and that is no crash.
    pub fn leave(&mut self) {
        self.set(0);
    }

    /// Call this when the app is on screen again.
    pub fn enter(&mut self) {
        if self.failed == 0 {
            self.set(1);
        }
    }

    fn set(&mut self, failed: u32) {
        self.failed = failed;
        if let Err(error) = write_atomically(&self.path, failed.to_string().as_bytes()) {
            tracing::warn!(%error, "could not remember how the last start went");
        }
    }
}

fn read_count(path: &Path) -> u32 {
    fs::read_to_string(path).ok().and_then(|text| text.trim().parse().ok()).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_say_nothing_personal() {
        for (text, clean) in [
            ("index out of bounds: the len is 3", "index out of bounds: the len is 3"),
            ("failed to load https://bank.example/me?id=1 twice", "failed to load <address> twice"),
            ("host mail.google.com:443 refused", "host <host> refused"),
            ("user me@home.example was", "user <email> was"),
            ("peer 192.168.1.20 and fe80::1:2", "peer <ip> and <ip>"),
            ("called `my secret word` on", "called `…` on"),
            ("bad \"x\" and \"a b\"!", "bad \"…\" and \"…\"!"),
            ("call 0123456789 now", "call <number> now"),
            ("at /home/me/src/page.rs:12:3", "at …/page.rs:12:3"),
            ("at dev.example.Main$1.run(Main.kt:12)", "at dev.example.Main$1.run(Main.kt:12)"),
            ("java.lang.IllegalStateException: x", "java.lang.IllegalStateException: x"),
            ("com.rust.app", "com.rust.app"),
            ("unfinished \"quote goes on", "unfinished \"…"),
        ] {
            assert_eq!(sanitize(text, 1000), clean, "for {text}");
        }
        assert_eq!(sanitize("one\ntwo", 1000), "one\ntwo");
        assert_eq!(sanitize("éé", 3), "é");
    }

    #[test]
    fn reports_are_listed_and_limited() {
        let directory = tempfile::tempdir().unwrap();
        let reports = CrashReports::new(directory.path().join("crashes"), "1.0");
        assert!(reports.list().is_empty());
        for number in 0..MAX_REPORTS + 3 {
            reports.write("rust", &format!("number {number}"), "at x.rs:1").unwrap();
        }
        let list = reports.list();
        assert_eq!(list.len(), MAX_REPORTS);
        assert_eq!(list[0].summary, format!("number {}", MAX_REPORTS + 2));
        assert_eq!((list[0].source.as_str(), list[0].version.as_str()), ("rust", "1.0"));
        fs::write(directory.path().join("crashes/9.json"), "broken").unwrap();
        assert_eq!(reports.list().len(), MAX_REPORTS);
        reports.clear().unwrap();
        assert!(reports.list().is_empty());
    }

    #[test]
    fn two_crashes_in_a_row_are_a_loop() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("launch");
        assert!(!LaunchGuard::begin(&path).is_crash_loop());
        assert!(!LaunchGuard::begin(&path).is_crash_loop());
        let mut third = LaunchGuard::begin(&path);
        assert!(third.is_crash_loop());
        third.leave();
        assert!(!LaunchGuard::begin(&path).is_crash_loop(), "it ended in the background");

        let mut guard = LaunchGuard::begin(&path);
        guard.leave();
        guard.enter();
        guard.enter();
        assert_eq!(read_count(&path), 1);
    }
}
