//! HTTP caching helpers: `Cache-Control`, freshness and a bounded memory cache.
//!
//! The engine keeps its own HTTP cache for page loads. These helpers serve responses
//! the browser produces or fetches itself, such as filter lists and favicons.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use url::Url;

/// Ceiling on heuristic freshness (RFC 9111 §4.2.2 suggests staying modest).
const MAX_HEURISTIC_FRESHNESS: Duration = Duration::from_secs(24 * 60 * 60);

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct CacheControl {
    pub no_store: bool,
    pub no_cache: bool,
    pub immutable: bool,
    pub max_age: Option<Duration>,
    pub stale_while_revalidate: Option<Duration>,
}

impl CacheControl {
    pub fn parse(header: &str) -> Self {
        let mut parsed = Self::default();
        for directive in header.split(',') {
            let (name, value) = match directive.split_once('=') {
                Some((name, value)) => (name.trim(), Some(value.trim().trim_matches('"'))),
                None => (directive.trim(), None),
            };
            match name.to_ascii_lowercase().as_str() {
                "no-store" => parsed.no_store = true,
                "no-cache" => parsed.no_cache = true,
                "immutable" => parsed.immutable = true,
                // An unreadable lifetime must count as stale (RFC 9111 §4.2.1).
                "max-age" => parsed.max_age = Some(parse_seconds(value).unwrap_or_default()),
                "stale-while-revalidate" => parsed.stale_while_revalidate = parse_seconds(value),
                _ => {}
            }
        }
        parsed
    }
}

fn parse_seconds(value: Option<&str>) -> Option<Duration> {
    let digits = value?;
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    // Lifetimes too large to represent are clamped, as RFC 9111 §1.2.2 requires.
    Some(Duration::from_secs(digits.parse::<u32>().unwrap_or(u32::MAX).into()))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Freshness {
    Fresh,
    /// Usable now, but fetch a new copy in the background.
    StaleWhileRevalidate,
    Stale,
}

/// Judges a stored response. `since_modified` is the time between `Last-Modified`
/// and `Date`, used only when the server gave no explicit lifetime.
pub fn freshness(
    control: &CacheControl,
    age: Duration,
    since_modified: Option<Duration>,
) -> Freshness {
    if control.no_store || control.no_cache {
        return Freshness::Stale;
    }
    let lifetime = control.max_age.unwrap_or_else(|| {
        since_modified.map_or(Duration::ZERO, |elapsed| (elapsed / 10).min(MAX_HEURISTIC_FRESHNESS))
    });
    if age < lifetime {
        Freshness::Fresh
    } else if control
        .stale_while_revalidate
        .is_some_and(|window| age < lifetime.saturating_add(window))
    {
        Freshness::StaleWhileRevalidate
    } else {
        Freshness::Stale
    }
}

/// Cache key partitioned by the page's site, so that a site cannot learn what
/// was loaded elsewhere by timing cache hits.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct CacheKey {
    partition: String,
    url: String,
}

impl CacheKey {
    pub fn new(top_level: &Url, url: &Url) -> Self {
        let mut url = url.clone();
        url.set_fragment(None);
        Self { partition: top_level.origin().ascii_serialization(), url: url.into() }
    }

    fn size(&self) -> usize {
        self.partition.len() + self.url.len()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct StoredResponse {
    pub content_type: Option<String>,
    pub control: CacheControl,
    pub since_modified: Option<Duration>,
    pub body: Arc<[u8]>,
}

#[derive(Debug)]
struct Slot {
    response: StoredResponse,
    stored_at: Instant,
    last_used: u64,
    size: usize,
}

/// Least-recently-used cache bounded by total bytes.
#[derive(Debug)]
pub struct MemoryCache {
    slots: HashMap<CacheKey, Slot>,
    capacity: usize,
    used: usize,
    clock: u64,
}

impl MemoryCache {
    pub fn new(capacity: usize) -> Self {
        Self { slots: HashMap::new(), capacity, used: 0, clock: 0 }
    }

    pub fn len(&self) -> usize {
        self.slots.len()
    }

    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    pub fn used_bytes(&self) -> usize {
        self.used
    }

    /// Stores a response. Returns whether it was kept: `no-store` responses and
    /// ones larger than the whole cache are not (any older copy is dropped either way).
    pub fn insert(&mut self, key: CacheKey, response: StoredResponse, now: Instant) -> bool {
        self.remove(&key);
        let size = key.size()
            + response.body.len()
            + response.content_type.as_ref().map_or(0, String::len);
        if response.control.no_store || size > self.capacity {
            return false;
        }
        while self.used + size > self.capacity {
            self.evict_least_recently_used();
        }
        self.used += size;
        self.clock += 1;
        self.slots.insert(key, Slot { response, stored_at: now, last_used: self.clock, size });
        true
    }

    pub fn get(&mut self, key: &CacheKey, now: Instant) -> Option<(StoredResponse, Freshness)> {
        self.clock += 1;
        let slot = self.slots.get_mut(key)?;
        slot.last_used = self.clock;
        let age = now.saturating_duration_since(slot.stored_at);
        let state = freshness(&slot.response.control, age, slot.response.since_modified);
        Some((slot.response.clone(), state))
    }

    pub fn remove(&mut self, key: &CacheKey) {
        if let Some(slot) = self.slots.remove(key) {
            self.used -= slot.size;
        }
    }

    pub fn clear(&mut self) {
        self.slots.clear();
        self.used = 0;
    }

    fn evict_least_recently_used(&mut self) {
        let oldest =
            self.slots.iter().min_by_key(|(_, slot)| slot.last_used).map(|(key, _)| key.clone());
        if let Some(key) = oldest {
            self.remove(&key);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn seconds(value: u64) -> Duration {
        Duration::from_secs(value)
    }

    fn key(page: &str, url: &str) -> CacheKey {
        CacheKey::new(&Url::parse(page).unwrap(), &Url::parse(url).unwrap())
    }

    fn response(control: &str, body: usize) -> StoredResponse {
        StoredResponse {
            content_type: None,
            control: CacheControl::parse(control),
            since_modified: None,
            body: vec![0; body].into(),
        }
    }

    #[test]
    fn parses_cache_control() {
        assert_eq!(
            CacheControl::parse(r#"public, Max-Age="60" , stale-while-revalidate=30, IMMUTABLE"#),
            CacheControl {
                max_age: Some(seconds(60)),
                stale_while_revalidate: Some(seconds(30)),
                immutable: true,
                ..Default::default()
            }
        );
        assert_eq!(CacheControl::parse("max-age=-1").max_age, Some(Duration::ZERO));
        assert_eq!(
            CacheControl::parse("max-age=99999999999999999999").max_age,
            Some(seconds(u32::MAX.into()))
        );
        assert!(CacheControl::parse("no-store").no_store);
        assert_eq!(CacheControl::parse(""), CacheControl::default());
    }

    #[test]
    fn freshness_boundaries() {
        let control = CacheControl::parse("max-age=60, stale-while-revalidate=30");
        assert_eq!(freshness(&control, seconds(59), None), Freshness::Fresh);
        assert_eq!(freshness(&control, seconds(60), None), Freshness::StaleWhileRevalidate);
        assert_eq!(freshness(&control, seconds(90), None), Freshness::Stale);
        let no_cache = CacheControl::parse("no-cache, max-age=60");
        assert_eq!(freshness(&no_cache, Duration::ZERO, None), Freshness::Stale);

        let silent = CacheControl::default();
        assert_eq!(freshness(&silent, Duration::ZERO, None), Freshness::Stale);
        assert_eq!(freshness(&silent, seconds(9), Some(seconds(100))), Freshness::Fresh);
        assert_eq!(freshness(&silent, seconds(10), Some(seconds(100))), Freshness::Stale);
        let ancient = Some(seconds(u32::MAX.into()));
        assert_eq!(freshness(&silent, MAX_HEURISTIC_FRESHNESS, ancient), Freshness::Stale);
    }

    #[test]
    fn keys_are_partitioned_by_site_and_ignore_fragments() {
        let shared = "https://cdn.test/lib.js";
        assert_ne!(key("https://a.test/", shared), key("https://b.test/", shared));
        assert_eq!(
            key("https://a.test/1", shared),
            key("https://a.test/2", &format!("{shared}#x"))
        );
    }

    #[test]
    fn evicts_least_recently_used_within_the_byte_budget() {
        let now = Instant::now();
        let keys: Vec<_> =
            (0..4).map(|i| key("https://a.test/", &format!("https://a.test/{i}"))).collect();
        let entry = keys[0].size() + 100;
        let mut cache = MemoryCache::new(entry * 3);
        for key in &keys[..3] {
            assert!(cache.insert(key.clone(), response("max-age=60", 100), now));
        }
        assert_eq!(cache.used_bytes(), entry * 3);
        cache.get(&keys[0], now).unwrap();
        cache.insert(keys[3].clone(), response("max-age=60", 100), now);
        assert!(cache.get(&keys[1], now).is_none(), "1 was the least recently used");
        assert!(cache.get(&keys[0], now).is_some());

        cache.insert(keys[0].clone(), response("max-age=60", 10), now);
        assert_eq!(cache.used_bytes(), entry * 3 - 90, "replacing releases the old size");
        assert_eq!(cache.get(&keys[0], now + seconds(60)).unwrap().1, Freshness::Stale);
        cache.clear();
        assert!(cache.is_empty() && cache.used_bytes() == 0);
    }

    #[test]
    fn refuses_what_it_must_not_or_cannot_keep() {
        let now = Instant::now();
        let key = key("https://a.test/", "https://a.test/");
        let mut cache = MemoryCache::new(1000);
        cache.insert(key.clone(), response("max-age=60", 10), now);
        assert!(!cache.insert(key.clone(), response("no-store", 10), now));
        assert!(cache.get(&key, now).is_none(), "the outdated copy must go too");
        assert!(!cache.insert(key, response("", 1000), now));
        assert_eq!(cache.used_bytes(), 0);
    }
}
