//! Ad and tracker blocking: which requests to refuse and which elements to hide.
//!
//! The rules come from filter lists (see [`FilterStore`](crate::FilterStore)) and
//! are matched by the `adblock` crate. The user can turn blocking off everywhere or
//! for single sites.

use std::collections::{HashSet, VecDeque};
use std::fmt;
use std::hash::{BuildHasher, RandomState};
use std::sync::{Arc, Mutex, PoisonError, RwLock};

use adblock::Engine;
use adblock::cosmetic_filter_cache::{ProceduralOrActionFilter, UrlSpecificResources};
use adblock::lists::{FilterSet, ParseOptions};
use adblock::request::Request;
use adblock::resources::PermissionMask;
use browser_core::Blocking;
use url::Url;

use crate::names::registrable_domain;
use crate::policy::{BlockReason, Decision, RequestPolicy};
use crate::request::{RequestInfo, ResourceKind};
use crate::scriptlets::{self, TRUSTED};
use crate::shields::Shields;

/// Pages whose cosmetic rules are remembered. Looking them up copies every generic
/// selector, and a page asks again each time it adds elements.
const REMEMBERED_PAGES: usize = 8;
const MAX_STYLESHEET: usize = 1024 * 1024;
const MAX_SELECTOR: usize = 2048;
const MAX_STYLE: usize = 512;
/// Limits on the class names (and ids) taken from a page in one call.
const MAX_NAMES: usize = 10_000;
const MAX_NAME: usize = 256;
/// Rules for one page that need a script.
const MAX_PROCEDURES: usize = 200;
const MAX_GENERIC_SELECTORS: usize = 256 * 1024;

/// What the user touched right before a page did something.
#[derive(Clone, Debug, Default)]
pub struct Tap {
    /// The address of the link, if it was one.
    pub link: Option<Url>,
    /// Whether it was something that does something: a button, or whatever looks like one.
    pub on_control: bool,
    /// Whether it has opened a window already.
    pub is_used: bool,
}

/// Decides what is blocked and hidden. Clones share the same rules and settings.
#[derive(Clone)]
pub struct ContentBlocker(Arc<Shared>);

struct Shared {
    /// Replaced as a whole, so that requests only wait for a pointer to be swapped.
    rules: RwLock<Arc<Rules>>,
    /// Against cookie notices. Apart from the rest, because some sites have them on
    /// while others do not. `None` as long as no site needs them.
    notices: RwLock<Option<Arc<Rules>>>,
    shields: Shields,
}

impl fmt::Debug for ContentBlocker {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ContentBlocker")
            .field("shields", &self.0.shields)
            .finish_non_exhaustive()
    }
}

impl Default for ContentBlocker {
    fn default() -> Self {
        Self::new()
    }
}

impl ContentBlocker {
    /// Starts with the built-in rules, until better ones are installed.
    pub fn new() -> Self {
        Self(Arc::new(Shared {
            rules: RwLock::new(Arc::new(Rules::new(engine_from_lists([(
                BUILT_IN_RULES.to_owned(),
                false,
            )])))),
            notices: RwLock::default(),
            shields: Shields::default(),
        }))
    }

    /// What applies where.
    pub fn shields(&self) -> &Shields {
        &self.0.shields
    }

    /// Replaces all rules, normally with the result of
    /// [`FilterStore::load`](crate::FilterStore::load).
    pub fn install(&self, engine: Engine) {
        let mut rules = Arc::new(Rules::new(engine));
        {
            let mut current = self.0.rules.write().unwrap_or_else(PoisonError::into_inner);
            std::mem::swap(&mut *current, &mut rules);
        }
        // The old rules are freed here, after the lock.
    }

    /// The same for the rules against cookie notices, from
    /// [`FilterStore::load_notices`](crate::FilterStore::load_notices).
    pub fn install_notices(&self, engine: Option<Engine>) {
        let mut rules = engine.map(|engine| Arc::new(Rules::new(engine)));
        {
            let mut current = self.0.notices.write().unwrap_or_else(PoisonError::into_inner);
            std::mem::swap(&mut *current, &mut rules);
        }
    }

    pub fn has_notices(&self) -> bool {
        self.0.notices.read().unwrap_or_else(PoisonError::into_inner).is_some()
    }

    /// Whether blocking applies on this page: it is on, and the page is a website
    /// whose shield is up.
    pub fn protects(&self, page: &Url) -> bool {
        self.0.shields.blocking(page) != Blocking::Off
    }

    /// The sets of rules that apply on a page.
    fn rules_for(&self, page: &Url) -> impl Iterator<Item = Arc<Rules>> {
        let ads = self
            .protects(page)
            .then(|| self.0.rules.read().unwrap_or_else(PoisonError::into_inner).clone());
        let notices = self
            .0
            .shields
            .blocks_notices(page)
            .then(|| self.0.notices.read().unwrap_or_else(PoisonError::into_inner).clone());
        ads.into_iter().chain(notices.flatten())
    }

    /// CSS that hides the ads known to be on this page. It does not cover the rules
    /// for all sites that name a class or an id, because there are far too many:
    /// see [`generic_selectors`](Self::generic_selectors).
    pub fn stylesheet(&self, page: &Url) -> Option<String> {
        // One rule per selector, because an engine drops the whole rule if it does
        // not understand one selector in it.
        let mut rules: Vec<String> = Vec::new();
        for resources in self.rules_for(page).map(|rules| rules.cosmetic_resources(page)) {
            let hidden = resources.hide_selectors.iter().filter(|it| is_safe_selector(it));
            rules.extend(hidden.map(|selector| format!("{selector}{{display:none!important}}\n")));
            let styled = resources.procedural_actions.iter();
            rules.extend(styled.filter_map(|filter| styled_rule(filter)));
        }
        // Sets have no order of their own; the same page should get the same sheet.
        rules.sort_unstable();
        rules.dedup();

        let mut stylesheet =
            String::with_capacity(rules.iter().map(String::len).sum::<usize>().min(MAX_STYLESHEET));
        for rule in rules {
            if stylesheet.len() + rule.len() <= MAX_STYLESHEET {
                stylesheet.push_str(&rule);
            }
        }
        (!stylesheet.is_empty()).then_some(stylesheet)
    }

    /// Selectors to hide because of classes and ids that occur on the page. Each one
    /// belongs in a CSS rule of its own, as in [`stylesheet`](Self::stylesheet).
    pub fn generic_selectors(&self, page: &Url, classes: &[String], ids: &[String]) -> Vec<String> {
        let mut room = MAX_GENERIC_SELECTORS;
        let mut seen = HashSet::new();
        self.rules_for(page)
            .flat_map(|rules| {
                let resources = rules.cosmetic_resources(page);
                if resources.generichide {
                    return Vec::new();
                }
                rules.engine.hidden_class_id_selectors(
                    bounded(classes),
                    bounded(ids),
                    &resources.exceptions,
                )
            })
            .filter(|selector| is_safe_selector(selector))
            .filter(|selector| seen.insert(selector.clone()))
            .take_while(|selector| {
                let fits = selector.len() <= room;
                room = room.saturating_sub(selector.len());
                fits
            })
            .collect()
    }

    /// Code to run in a page before its own scripts, from rules such as
    /// `example.com##+js(…)`. Empty for most pages.
    pub fn scripts(&self, page: &Url) -> String {
        // YouTube has scripts of its own in the app, and two that change the same answers
        // would get in each other's way.
        let is_youtube = page.host_str().is_some_and(|host| {
            matches!(registrable_domain(host), "youtube.com" | "youtube-nocookie.com")
        });
        if is_youtube {
            return String::new();
        }
        self.rules_for(page)
            .map(|rules| rules.cosmetic_resources(page))
            .filter(|resources| !resources.injected_script.is_empty())
            // Nothing of it may be visible to the page.
            .map(|resources| format!("(() => {{\n{}\n}})();\n", resources.injected_script))
            .collect()
    }

    /// Rules that CSS cannot express, as JSON: they look at texts, or remove something. The
    /// script in the page carries them out.
    pub fn procedures(&self, page: &Url) -> Vec<String> {
        let mut found: Vec<String> = self
            .rules_for(page)
            .flat_map(|rules| {
                let resources = rules.cosmetic_resources(page);
                let filters = resources.procedural_actions.iter();
                filters.filter(|filter| styled_rule(filter).is_none()).cloned().collect::<Vec<_>>()
            })
            .collect();
        found.sort_unstable();
        found.truncate(MAX_PROCEDURES);
        found
    }

    /// Whether a window that a page opens is one that nobody asked for. Engines only stop
    /// windows without any tap, so pages wait for one, wherever it goes.
    ///
    /// `url` is `None` while the window is still empty, and `tap` if nothing is known about
    /// what was touched.
    pub fn refuses_window(&self, page: &Url, url: Option<&Url>, tap: Option<&Tap>) -> bool {
        if !self.protects(page) {
            return false;
        }
        let site = |url: &Url| url.host_str().map(registrable_domain).map(str::to_owned);
        let is_web = |url: &Url| matches!(url.scheme(), "http" | "https");
        let link = tap.and_then(|tap| tap.link.as_ref()).filter(|link| is_web(link));
        let matches = |kind| {
            url.filter(|url| is_web(url)).is_some_and(|url| {
                Request::new(url.as_str(), page.as_str(), kind, "GET").is_ok_and(|question| {
                    self.rules_for(page)
                        .any(|rules| rules.engine.check_network_request(&question).should_block())
                })
            })
        };
        if matches("popup") {
            return true;
        }
        if url.is_some_and(|url| !is_web(url) || site(url) == site(page)) {
            return false;
        }
        // Whoever taps a link wants to go there, whatever lists say about the place.
        if let (Some(link), Some(url)) = (link, url) {
            let leads_there = site(link) == site(url)
                || link.host_str().is_some_and(|host| url.as_str().contains(host));
            if leads_there {
                return false;
            }
        }
        // A rule against everything from this place.
        if matches("other") {
            return true;
        }
        let Some(tap) = tap else { return false };
        // A second window for the same tap, one instead of the link that was tapped, or one
        // for a tap on nothing in particular.
        tap.is_used || link.is_some() || !tap.on_control
    }

    /// Whether to let a request go on, and if not, what the page gets instead, if anything.
    fn blocked(&self, page: &Url, request: &RequestInfo) -> Option<Option<String>> {
        let is_strict = self.0.shields.blocking(page) == Blocking::Aggressive;
        let blocks = |url: &Url| {
            // The method only matters to rules that name one.
            let kind = type_name(request.kind);
            let Ok(question) = Request::new(url.as_str(), page.as_str(), kind, &request.method)
            else {
                return None;
            };
            // Strict blocking only concerns what comes from somewhere else.
            let is_strict = is_strict && question.is_third_party;
            if is_strict && request.kind == ResourceKind::Ping {
                return Some(None);
            }
            self.rules_for(page).find_map(|rules| {
                let result = rules.engine.check_network_request(&question);
                (result.should_block() || (is_strict && result.filter.is_some()))
                    .then_some(result.redirect)
            })
        };
        if let Some(blocked) = blocks(&request.url) {
            return Some(blocked);
        }
        // A tracker behind a name of the page's own site.
        let real = request.canonical.as_deref().filter(|_| is_strict).and_then(|host| {
            let mut url = request.url.clone();
            url.set_host(Some(host)).ok()?;
            Some(url)
        });
        real.and_then(|url| blocks(&url))
    }
}

/// What YouTube cannot work without: its player, its pictures, and the addresses from
/// which it gets pages, comments and settings. Lists have blocked some of these by
/// mistake, and then buttons do nothing. Ads that come this way are cut out of the
/// answers instead: see `youtube.js` in the app.
fn is_essential(url: &Url) -> bool {
    /// Parts of the interface under `/youtubei/v1/` that only collect data.
    const COLLECTORS: [&str; 3] = ["log_event", "log_interaction", "att/log"];
    let Some(host) = url.host_str() else { return false };
    let is_of = |domain: &str| {
        host.strip_suffix(domain).is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
    };
    if is_of("ytimg.com") {
        return true;
    }
    let path = url.path();
    if is_of("googlevideo.com") {
        return path.starts_with("/videoplayback") || path.starts_with("/initplayback");
    }
    if !is_of("youtube.com") {
        return false;
    }
    match path.strip_prefix("/youtubei/v1/") {
        Some(name) => !COLLECTORS.contains(&name),
        None => path.starts_with("/s/") || path == "/iframe_api",
    }
}

/// An engine, and what it recently said about pages. They live and die together, so
/// that answers from old rules are never used with new ones.
struct Rules {
    engine: Engine,
    /// Keyed by a hash, to avoid keeping a list of visited addresses in memory.
    pages: Mutex<VecDeque<(u64, Arc<UrlSpecificResources>)>>,
    hasher: RandomState,
}

impl Rules {
    fn new(engine: Engine) -> Self {
        Self { engine, pages: Mutex::default(), hasher: RandomState::new() }
    }

    fn cosmetic_resources(&self, page: &Url) -> Arc<UrlSpecificResources> {
        // The path matters: exceptions can be limited to part of a site.
        let address = page.as_str().split('#').next().unwrap_or_default();
        let key = self.hasher.hash_one(address);
        let find = |pages: &VecDeque<(u64, Arc<UrlSpecificResources>)>| {
            pages.iter().find(|(known, _)| *known == key).map(|(_, resources)| resources.clone())
        };
        if let Some(known) = find(&self.pages.lock().unwrap_or_else(PoisonError::into_inner)) {
            return known;
        }
        let resources = Arc::new(self.engine.url_cosmetic_resources(address));
        let mut pages = self.pages.lock().unwrap_or_else(PoisonError::into_inner);
        if find(&pages).is_none() {
            pages.truncate(REMEMBERED_PAGES - 1);
            pages.push_front((key, resources.clone()));
        }
        resources
    }
}

/// Refuses requests for ads and trackers.
#[derive(Debug)]
pub struct AdblockPolicy(pub ContentBlocker);

impl RequestPolicy for AdblockPolicy {
    fn name(&self) -> &'static str {
        "adblock"
    }

    fn evaluate(&self, request: &RequestInfo) -> Option<Decision> {
        // Following a link is the user's choice, wherever it leads.
        if request.kind == ResourceKind::Document
            || !matches!(request.url.scheme(), "http" | "https" | "ws" | "wss")
        {
            return None;
        }
        // Without a page, nothing says whose rules apply or what is third-party.
        let page = request.page.as_ref().or(request.initiator.as_ref())?;
        if is_essential(&request.url) {
            return None;
        }
        let stand_in = self.0.blocked(page, request)?;
        let reason = BlockReason::Filter(request.url.host_str().unwrap_or_default().to_owned());
        Some(match stand_in {
            Some(url) => Decision::Substitute(url, reason),
            None => Decision::Block(reason),
        })
    }
}

/// What filter lists call this kind of request.
fn type_name(kind: ResourceKind) -> &'static str {
    match kind {
        ResourceKind::Document => "document",
        ResourceKind::Frame => "subdocument",
        ResourceKind::Script | ResourceKind::Worker => "script",
        ResourceKind::Style => "stylesheet",
        ResourceKind::Image => "image",
        ResourceKind::Font => "font",
        ResourceKind::Media => "media",
        ResourceKind::Fetch => "xmlhttprequest",
        ResourceKind::Ping => "ping",
        ResourceKind::Other => "other",
    }
}

fn bounded(names: &[String]) -> impl Iterator<Item = &String> {
    names.iter().filter(|name| name.len() <= MAX_NAME).take(MAX_NAMES)
}

/// A CSS rule for a filter that changes the style of elements, if CSS can express it.
fn styled_rule(filter: &str) -> Option<String> {
    let filter: ProceduralOrActionFilter = serde_json::from_str(filter).ok()?;
    let (selector, style) = filter.as_css()?;
    (is_safe_selector(&selector) && is_safe_style(&style))
        .then(|| format!("{selector}{{{style}}}\n"))
}

/// Whether a selector can stand in a stylesheet without affecting what follows it.
fn is_safe_selector(selector: &str) -> bool {
    !selector.trim().is_empty()
        && selector.len() <= MAX_SELECTOR
        && !selector.trim_start().starts_with('@')
        && is_self_contained(selector)
}

/// Whether declarations only change how elements look, and load nothing.
fn is_safe_style(style: &str) -> bool {
    let lower = style.to_ascii_lowercase();
    !style.trim().is_empty()
        && style.len() <= MAX_STYLE
        // An escape could hide a function name.
        && !style.contains(['@', '\\'])
        && !["url(", "src(", "image(", "image-set("].iter().any(|loads| lower.contains(loads))
        && is_self_contained(style)
}

/// Whether every quote and bracket is closed, so that the text ends where it seems to.
fn is_self_contained(text: &str) -> bool {
    if text.contains(['{', '}'])
        || text.contains("/*")
        || text.contains("</")
        || text.contains(char::is_control)
    {
        return false;
    }
    let mut quote = None;
    let mut brackets = Vec::new();
    let mut characters = text.char_indices();
    while let Some((position, character)) = characters.next() {
        match character {
            '\\' => {
                if characters.next().is_none() {
                    return false;
                }
            }
            _ if quote.is_some() => {
                if quote == Some(character) {
                    quote = None;
                }
            }
            '"' | '\'' => quote = Some(character),
            '(' => {
                // Quotes have no meaning inside url(…).
                let name = position.checked_sub(3).and_then(|start| text.get(start..position));
                if name.is_some_and(|name| name.eq_ignore_ascii_case("url")) {
                    return false;
                }
                brackets.push(')');
            }
            '[' => brackets.push(']'),
            ')' | ']' if brackets.pop() != Some(character) => return false,
            _ => {}
        }
    }
    quote.is_none() && brackets.is_empty()
}

/// Compiles filter lists, each with whether it may use the scripts that need trust.
pub(crate) fn engine_from_lists(lists: impl IntoIterator<Item = (String, bool)>) -> Engine {
    let mut set = FilterSet::new(false);
    for (list, is_trusted) in lists {
        let permissions = if is_trusted { TRUSTED } else { PermissionMask::default() };
        set.add_filter_list(list, ParseOptions { permissions, ..Default::default() });
    }
    with_resources(Engine::new_with_filter_set(set))
}

/// The compiled form does not contain what rules refer to.
pub(crate) fn with_resources(mut engine: Engine) -> Engine {
    engine.use_resources(scriptlets::resources());
    engine
}

/// Well-known advertising and tracking services, so that a first start without a
/// network connection is not unprotected. Only hosts that pages work without. The rules for
/// the phone itself let a test page see that scripts and texts of rules work.
pub(crate) const BUILT_IN_RULES: &str = "\
! Title: Built-in rules
127.0.0.1##+js(set, rustBrowserSelfCheck, true)
127.0.0.1##p:has-text(/^Rust Browser self-check$/)
||2mdn.net^$third-party
||33across.com^$third-party
||3lift.com^$third-party
||adform.net^$third-party
||adnxs.com^$third-party
||adroll.com^$third-party
||ads-twitter.com^$third-party
||adsafeprotected.com^$third-party
||adsrvr.org^$third-party
||adtechus.com^$third-party
||agkn.com^$third-party
||amazon-adsystem.com^$third-party
||amplitude.com^$third-party
||app-measurement.com^$third-party
||bat.bing.com^$third-party
||bidswitch.net^$third-party
||bluekai.com^$third-party
||casalemedia.com^$third-party
||chartbeat.com^$third-party
||chartbeat.net^$third-party
||clarity.ms^$third-party
||contextweb.com^$third-party
||crazyegg.com^$third-party
||criteo.com^$third-party
||criteo.net^$third-party
||crwdcntrl.net^$third-party
||demdex.net^$third-party
||doubleclick.net^$third-party
||doubleverify.com^$third-party
||everesttech.net^$third-party
||exelator.com^$third-party
||fullstory.com^$third-party
||google-analytics.com^$third-party
||googleadservices.com^$third-party
||googlesyndication.com^$third-party
||gumgum.com^$third-party
||hotjar.com^$third-party
||imrworldwide.com^$third-party
||indexww.com^$third-party
||krxd.net^$third-party
||lijit.com^$third-party
||mathtag.com^$third-party
||mc.yandex.ru^$third-party
||media.net^$third-party
||mgid.com^$third-party
||mixpanel.com^$third-party
||moatads.com^$third-party
||mouseflow.com^$third-party
||omtrdc.net^$third-party
||openx.net^$third-party
||outbrain.com^$third-party
||popads.net^$third-party
||propellerads.com^$third-party
||pubmatic.com^$third-party
||quantserve.com^$third-party
||revcontent.com^$third-party
||rlcdn.com^$third-party
||rubiconproject.com^$third-party
||scorecardresearch.com^$third-party
||serving-sys.com^$third-party
||sharethrough.com^$third-party
||smartadserver.com^$third-party
||taboola.com^$third-party
||tapad.com^$third-party
||teads.tv^$third-party
||yieldmo.com^$third-party
||zedo.com^$third-party
##.adsbygoogle
##.OUTBRAIN
##.trc_related_container
##iframe[src*=\".doubleclick.net/\"]
##iframe[id^=\"google_ads_iframe\"]
##div[id^=\"div-gpt-ad\"]
##div[id^=\"taboola-\"]
";

/// The most common cookie notices, for as long as the real list is missing. Only
/// notices that do not cover the page or stop it from scrolling can be hidden this
/// way; for the others the script that shows them is blocked too.
pub(crate) const COOKIE_NOTICE_RULES: &str = "\
! Title: Built-in cookie notice rules
||consensu.org^$third-party
||consent.cookiebot.com^$third-party
||consent.trustarc.com^$third-party
||cookie-script.com^$third-party
||cookielaw.org^$third-party
||cookieyes.com^$third-party
||cdn.iubenda.com^$third-party
||consentmanager.net^$third-party
||osano.com^$third-party
||privacy-center.org^$third-party
||quantcast.mgr.consensu.org^$third-party
||sp-prod.net^$third-party
||usercentrics.eu^$third-party
###CybotCookiebotDialog
###CybotCookiebotDialogBodyUnderlay
###cookie-banner
###cookie-consent
###cookie-law-info-bar
###cookie-notice
###didomi-host
###hs-eu-cookie-confirmation
###iubenda-cs-banner
###moove_gdpr_cookie_info_bar
###onetrust-consent-sdk
###truste-consent-track
###usercentrics-root
##.cc-window
##.cky-consent-container
##.cky-overlay
##.cookie-banner
##.cookie-consent
##.cookie-notice
##.fc-consent-root
##.osano-cm-window
##.qc-cmp2-container
##div[id^=\"sp_message_container_\"]
";

#[cfg(test)]
mod tests {
    use browser_core::BrowserConfig;

    use super::*;
    use crate::shields::SiteRules;

    const DOWN: SiteRules =
        SiteRules { down: true, blocking: None, https_upgrade: None, block_notices: None };
    const PAGE: &str = "https://www.news.example/story";

    fn url(text: &str) -> Url {
        Url::parse(text).unwrap()
    }

    fn compile(rules: &str) -> Engine {
        engine_from_lists([(BUILT_IN_RULES.to_owned(), false), (rules.to_owned(), true)])
    }

    fn blocker(rules: &str) -> ContentBlocker {
        let blocker = ContentBlocker::new();
        blocker.install(compile(rules));
        blocker
    }

    fn request(kind: ResourceKind, page: &str, target: &str) -> RequestInfo {
        RequestInfo { kind, page: Some(url(page)), ..RequestInfo::document(url(target)) }
    }

    fn blocked(blocker: &ContentBlocker, request: &RequestInfo) -> bool {
        AdblockPolicy(blocker.clone()).evaluate(request).is_some()
    }

    fn names(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    #[test]
    fn built_in_rules_all_parse() {
        for line in BUILT_IN_RULES.lines().skip(1) {
            assert!(adblock::lists::parse_filter(line, true, Default::default()).is_ok(), "{line}");
        }
    }

    #[test]
    fn built_in_rules_block_third_parties_only() {
        let blocker = ContentBlocker::new();
        let ad = "https://stats.g.doubleclick.net/collect?x=1";
        assert_eq!(
            AdblockPolicy(blocker.clone()).evaluate(&request(ResourceKind::Script, PAGE, ad)),
            Some(Decision::Block(BlockReason::Filter("stats.g.doubleclick.net".into())))
        );
        let own = request(ResourceKind::Script, "https://www.doubleclick.net/", ad);
        assert!(!blocked(&blocker, &own));
        let harmless = request(ResourceKind::Script, PAGE, "https://notdoubleclick.net/x.js");
        assert!(!blocked(&blocker, &harmless));
    }

    #[test]
    fn followed_links_and_local_content_are_never_blocked() {
        let blocker = ContentBlocker::new();
        let ad = "https://ad.doubleclick.net/click";
        assert!(!blocked(&blocker, &request(ResourceKind::Document, PAGE, ad)));
        assert!(blocked(&blocker, &request(ResourceKind::Frame, PAGE, ad)));
        let data = "data:text/html,https://ad.doubleclick.net/";
        assert!(!blocked(&blocker, &request(ResourceKind::Frame, PAGE, data)));
    }

    #[test]
    fn the_page_decides_and_the_initiator_stands_in_for_it() {
        let blocker = ContentBlocker::new();
        let ad = "https://ad.doubleclick.net/x.js";
        let mut info = request(ResourceKind::Script, PAGE, ad);
        info.initiator = Some(url("https://frame.doubleclick.net/"));
        assert!(blocked(&blocker, &info));
        info.page = None;
        assert!(!blocked(&blocker, &info));
        info.initiator = Some(url(PAGE));
        assert!(blocked(&blocker, &info));
        info.initiator = None;
        assert!(!blocked(&blocker, &info));
    }

    #[test]
    fn request_types_reach_the_rules() {
        for (kind, option) in [
            (ResourceKind::Frame, "subdocument"),
            (ResourceKind::Script, "script"),
            (ResourceKind::Worker, "script"),
            (ResourceKind::Style, "stylesheet"),
            (ResourceKind::Image, "image"),
            (ResourceKind::Font, "font"),
            (ResourceKind::Media, "media"),
            (ResourceKind::Fetch, "xmlhttprequest"),
            (ResourceKind::Ping, "ping"),
            (ResourceKind::Other, "other"),
        ] {
            let info = request(kind, PAGE, "https://cdn.example/thing");
            assert!(blocked(&blocker(&format!("||cdn.example^${option}")), &info), "{kind:?}");
            assert!(!blocked(&blocker(&format!("||cdn.example^$~{option}")), &info), "{kind:?}");
        }
        let socket = request(ResourceKind::Other, PAGE, "wss://cdn.example/live");
        assert!(blocked(&blocker("||cdn.example^$websocket"), &socket));
    }

    #[test]
    fn exceptions_win_over_blocking_rules() {
        let blocker = blocker(
            "||ads.example^\n@@||ads.example/player.js$script,domain=news.example\n/banner\\d+/",
        );
        let script = |page, target| blocked(&blocker, &request(ResourceKind::Script, page, target));
        assert!(!script(PAGE, "https://ads.example/player.js"));
        assert!(script("https://other.example/", "https://ads.example/player.js"));
        assert!(script(PAGE, "https://ads.example/track.js"));
        assert!(script(PAGE, "https://cdn.example/banner42.js"));
    }

    #[test]
    fn the_shield_can_be_lowered_everywhere_or_for_one_site() {
        let blocker = ContentBlocker::new();
        let other = "https://news.example.org/";
        let ad = |page| request(ResourceKind::Image, page, "https://ad.doubleclick.net/pixel");
        assert!(blocker.protects(&url(PAGE)));

        blocker.shields().set_site("news.example", DOWN);
        assert!(!blocker.protects(&url(PAGE)));
        assert!(!blocked(&blocker, &ad(PAGE)));
        assert_eq!(blocker.stylesheet(&url(PAGE)), None);
        assert!(blocker.generic_selectors(&url(PAGE), &names(&["adsbygoogle"]), &[]).is_empty());
        assert!(blocked(&blocker, &ad(other)));

        blocker.shields().replace_sites([("news.example.org".to_owned(), DOWN)]);
        assert!(blocked(&blocker, &ad(PAGE)));
        assert!(!blocked(&blocker, &ad(other)));
        blocker.shields().set_site("news.example.org", SiteRules::default());
        assert!(blocked(&blocker, &ad(other)));

        // Clones, such as the one inside the policy, share the setting.
        let config = BrowserConfig { block_ads: false, ..Default::default() };
        blocker.clone().shields().configure(&config);
        assert!(!blocked(&blocker, &ad(PAGE)));
        assert_eq!(blocker.stylesheet(&url(PAGE)), None);
        assert!(!blocker.protects(&url("about:blank")));
    }

    fn aggressive() -> SiteRules {
        SiteRules { blocking: Some(Blocking::Aggressive), ..Default::default() }
    }

    #[test]
    fn aggressive_blocking_makes_no_exceptions_for_third_parties() {
        let blocker = blocker(
            "||ads.example^\n@@||ads.example/player.js$script\n\
             /promo/\n@@||news.example/promo/$script",
        );
        let script = |target| blocked(&blocker, &request(ResourceKind::Script, PAGE, target));
        let own = "https://static.news.example/promo/x.js";
        assert!(!script("https://ads.example/player.js") && !script(own));
        blocker.shields().set_site("news.example", aggressive());
        assert!(script("https://ads.example/player.js"));
        assert!(!script(own), "the page's own files keep their exceptions");
        assert!(!script("https://cdn.example/library.js"));
    }

    #[test]
    fn aggressive_blocking_looks_behind_names_and_stops_pings() {
        let blocker = blocker("||tracker.example^$third-party");
        let mut hidden = request(ResourceKind::Script, PAGE, "https://metrics.news.example/m.js");
        hidden.canonical = Some("news-example.tracker.example".into());
        let ping = |target| request(ResourceKind::Ping, PAGE, target);
        assert!(!blocked(&blocker, &hidden));
        assert!(!blocked(&blocker, &ping("https://cdn.example/seen")));
        blocker.shields().set_site("news.example", aggressive());
        assert!(blocked(&blocker, &hidden));
        assert!(blocked(&blocker, &ping("https://cdn.example/seen")));
        assert!(!blocked(&blocker, &ping("https://www.news.example/seen")));
        for harmless in ["edge.cdn.example", "www.news.example", "not a host/"] {
            hidden.canonical = Some(harmless.into());
            assert!(!blocked(&blocker, &hidden), "{harmless}");
        }
    }

    #[test]
    fn cookie_notices_have_rules_of_their_own() {
        let blocker = blocker("news.example##.ad");
        blocker.install_notices(Some(engine_from_lists([(
            "||consent.example^\nnews.example##.notice\n##.cookie-bar".to_owned(),
            true,
        )])));
        let script = || {
            blocked(&blocker, &request(ResourceKind::Script, PAGE, "https://consent.example/c.js"))
        };
        let bars = || blocker.generic_selectors(&url(PAGE), &names(&["cookie-bar"]), &[]);
        assert!(!script() && bars().is_empty());
        assert!(!blocker.stylesheet(&url(PAGE)).unwrap().contains(".notice"));

        let rules = SiteRules { block_notices: Some(true), ..Default::default() };
        blocker.shields().set_site("news.example", rules);
        assert!(script());
        assert_eq!(bars(), [".cookie-bar"]);
        let sheet = blocker.stylesheet(&url(PAGE)).unwrap();
        assert!(sheet.contains(".notice") && sheet.contains(".ad{"));

        // Also without blocking ads.
        let rules = SiteRules { blocking: Some(Blocking::Off), ..rules };
        blocker.shields().set_site("news.example", rules);
        assert!(script() && !blocker.stylesheet(&url(PAGE)).unwrap().contains(".ad{"));
        blocker.install_notices(None);
        assert!(!script());
    }

    #[test]
    fn youtube_keeps_what_it_needs_whatever_lists_say() {
        let blocker =
            blocker("||youtube.com^\n||ytimg.com^\n||googlevideo.com^\n||ytimg.com.evil^");
        let page = "https://m.youtube.com/watch?v=x";
        let fetch = |target| blocked(&blocker, &request(ResourceKind::Fetch, page, target));
        blocker.shields().set_site("youtube.com", aggressive());
        for needed in [
            "https://s.ytimg.com/yts/jsbin/player.js",
            "https://i.ytimg.com/vi/x/hqdefault.jpg",
            "https://m.youtube.com/s/player/1234/player_ias.vflset/base.js",
            "https://m.youtube.com/s/mweb/base.js",
            "https://m.youtube.com/youtubei/v1/player?prettyPrint=false",
            "https://www.youtube.com/youtubei/v1/next?key=1",
            "https://www.youtube.com/youtubei/v1/browse",
            "https://www.youtube.com/youtubei/v1/share/get_share_panel",
            "https://rr1---sn-4g5e.googlevideo.com/videoplayback?expire=1",
        ] {
            assert!(!fetch(needed), "{needed}");
        }
        for unwanted in [
            "https://www.youtube.com/youtubei/v1/log_event?alt=json",
            "https://www.youtube.com/pagead/interaction/",
            "https://www.youtube.com/api/stats/ads?ver=2",
            "https://s.ytimg.com.evil/x.js",
            "https://notyoutube.com.evil/s/x.js",
        ] {
            assert_eq!(fetch(unwanted), !unwanted.contains("notyoutube"), "{unwanted}");
        }
    }

    #[test]
    fn stylesheets_have_one_rule_per_selector() {
        let blocker = blocker(
            "news.example##.promo\nnews.example##div:unknown-thing(x)\nother.example##.other\n\
             ##.generic-class\n##aside[data-ad]\nnews.example#@#div[id^=\"div-gpt-ad\"]",
        );
        let sheet = blocker.stylesheet(&url(PAGE)).unwrap();
        for expected in [".promo", "div:unknown-thing(x)", "aside[data-ad]"] {
            let rule = format!("{expected}{{display:none!important}}");
            assert!(sheet.lines().any(|line| line == rule), "{expected} in {sheet}");
        }
        for absent in [".other", ".generic-class", "div-gpt-ad"] {
            assert!(!sheet.contains(absent), "{absent} in {sheet}");
        }
        assert_eq!(blocker.stylesheet(&url(PAGE)).unwrap(), sheet);
        let elsewhere = blocker.stylesheet(&url("https://third.example/")).unwrap();
        assert!(elsewhere.contains("div-gpt-ad") && !elsewhere.contains(".promo"));
        assert_eq!(blocker.stylesheet(&url("about:blank")), None);
    }

    #[test]
    fn generic_selectors_follow_what_is_on_the_page() {
        let blocker = blocker(
            "##.banner\n##.banner > .inner\n###sponsor\nnews.example#@#.banner\n\
             @@||quiet.example^$generichide\nquiet.example##.own",
        );
        let select = |page: &str, classes: &[&str], ids: &[&str]| {
            let mut found = blocker.generic_selectors(&url(page), &names(classes), &names(ids));
            found.sort();
            found
        };
        let third = "https://third.example/";
        assert_eq!(
            select(third, &["banner", "x", "banner"], &["sponsor"]),
            ["#sponsor", ".banner", ".banner > .inner"]
        );
        assert!(select(third, &["x"], &["banner"]).is_empty());
        assert_eq!(select(PAGE, &["banner"], &[]), [".banner > .inner"]);

        let quiet = "https://quiet.example/";
        assert!(select(quiet, &["banner"], &["sponsor"]).is_empty());
        let sheet = blocker.stylesheet(&url(quiet)).unwrap();
        assert_eq!(sheet, ".own{display:none!important}\n");
    }

    #[test]
    fn generic_selector_input_is_bounded() {
        let long = "a".repeat(MAX_NAME + 1);
        let blocker = blocker(&format!("##.{long}\n##.late"));
        let mut classes = vec!["x".to_owned(); MAX_NAMES];
        classes.push("late".into());
        assert!(blocker.generic_selectors(&url(PAGE), &classes, &[long]).is_empty());
        assert_eq!(blocker.generic_selectors(&url(PAGE), &names(&["late"]), &[]), [".late"]);
    }

    #[test]
    fn new_rules_replace_remembered_ones() {
        let blocker = blocker("news.example##.old");
        assert!(blocker.stylesheet(&url(PAGE)).unwrap().contains(".old"));
        blocker.install(compile("news.example##.new"));
        let sheet = blocker.stylesheet(&url(PAGE)).unwrap();
        assert!(sheet.contains(".new") && !sheet.contains(".old"));
    }

    #[test]
    fn only_a_few_pages_are_remembered() {
        let rules = Rules::new(compile(""));
        let first = rules.cosmetic_resources(&url("https://news.example/0"));
        let again = rules.cosmetic_resources(&url("https://news.example/0#part"));
        assert!(Arc::ptr_eq(&first, &again));
        for number in 1..20 {
            rules.cosmetic_resources(&url(&format!("https://news.example/{number}")));
        }
        assert_eq!(rules.pages.lock().unwrap().len(), REMEMBERED_PAGES);
    }

    #[test]
    fn styles_are_applied_if_they_are_plain_and_safe() {
        let blocker = blocker(
            "news.example##body:style(overflow: auto !important; position: static)\n\
             news.example##.bad1:style(background: url(https://evil.example/))\n\
             news.example##.bad2:style(background: u\\72l(//evil.example/))\n\
             news.example##.bad3:style(color: red} * {display: none)\n\
             news.example##.bad4:style(background: image-set(\"//evil.example/\" 1x))\n\
             news.example##.bad5:remove()",
        );
        let sheet = blocker.stylesheet(&url(PAGE)).unwrap();
        assert!(sheet.contains("body{overflow: auto !important; position: static}\n"), "{sheet}");
        assert!(!sheet.contains("bad") && !sheet.contains("evil"), "{sheet}");
    }

    #[test]
    fn hostile_selectors_are_dropped() {
        for good in [
            "div",
            ".md\\:flex > a[href^=\"http://x/?a=(\"]",
            "[style*=\"url(\"]",
            "div:not(.a, [b='c]'])",
        ] {
            assert!(is_safe_selector(good), "{good}");
        }
        for bad in [
            "",
            " ",
            "a{} b",
            "a}b",
            "a/* b",
            "a[b",
            "a(b",
            "a)b",
            "a([b)]",
            "a[b=\"c]",
            "a\\",
            "@import \"//evil.example\";a",
            "a</style>",
            "a\nb",
            "a:is(url(x')(')",
        ] {
            assert!(!is_safe_selector(bad), "{bad}");
        }
        assert!(!is_safe_selector(&"a".repeat(MAX_SELECTOR + 1)));

        let blocker =
            blocker("news.example##a} body {color:red\nnews.example##b[c\nnews.example##.fine");
        let sheet = blocker.stylesheet(&url(PAGE)).unwrap();
        assert!(sheet.contains(".fine{") && !sheet.contains("color") && !sheet.contains("b[c"));
    }

    #[test]
    fn stylesheets_are_bounded() {
        let filler = "x".repeat(MAX_SELECTOR - 100);
        let rules: String =
            (0..1000).map(|number| format!("news.example##.c{number}{filler}\n")).collect();
        let sheet = blocker(&rules).stylesheet(&url(PAGE)).unwrap();
        assert!(sheet.len() <= MAX_STYLESHEET && sheet.len() > MAX_STYLESHEET / 2);
        assert!(sheet.lines().all(|line| line.ends_with("{display:none!important}")));
    }

    #[test]
    fn blocked_files_have_stand_ins() {
        let blocker = blocker(
            "||ads.example/ima.js$script,redirect=google-ima.js\n||ads.example/x.js$script,redirect=unheard-of",
        );
        let decide = |address: &str| {
            AdblockPolicy(blocker.clone()).evaluate(&request(ResourceKind::Script, PAGE, address))
        };
        let Some(Decision::Substitute(file, _)) = decide("https://ads.example/ima.js") else {
            unreachable!()
        };
        assert!(file.starts_with("data:application/javascript;base64,"), "{file}");
        assert!(matches!(decide("https://ads.example/x.js"), Some(Decision::Block(_))));
    }

    #[test]
    fn scripts_run_only_where_rules_ask_for_them() {
        let rules = "news.example##+js(nowoif)\nnews.example##+js(set, a.b, true)\n\
                     news.example##+js(trusted-set-cookie, a, b)\nm.youtube.com##+js(nowoif)";
        let trusting = blocker(rules);
        let script = trusting.scripts(&url(PAGE));
        for part in [
            "noWindowOpenIf()",
            "setConstant(\"a.b\", \"true\")",
            "trustedSetCookie(\"a\", \"b\")",
            "function matcher(",
        ] {
            assert!(script.contains(part), "{part} in {script}");
        }
        assert_eq!(trusting.scripts(&url("https://third.example/")), "");
        assert_eq!(trusting.scripts(&url("https://m.youtube.com/")), "");
        let careful = ContentBlocker::new();
        careful.install(engine_from_lists([(rules.to_owned(), false)]));
        let script = careful.scripts(&url(PAGE));
        assert!(script.contains("noWindowOpenIf()") && !script.contains("trustedSetCookie"));
    }

    #[test]
    fn what_css_cannot_say_is_left_to_the_page() {
        let blocker = blocker(
            "news.example##.plain\nnews.example##div:has-text(Sponsored)\n\
             news.example##.old:remove()\nnews.example##.fine:style(color: red)",
        );
        let found = blocker.procedures(&url(PAGE)).join("\n");
        assert!(found.contains("Sponsored") && found.contains(".old"), "{found}");
        assert!(!found.contains(".plain") && !found.contains(".fine"), "{found}");
    }

    #[test]
    fn windows_that_nobody_asked_for_stay_closed() {
        let blocker = blocker("||popads.example^$popup\n||banners.example^");
        let on = |link: Option<&str>, on_control, is_used| {
            Some(Tap { link: link.map(url), on_control, is_used })
        };
        let refuses = |target: Option<&str>, tap: Option<Tap>| {
            blocker.refuses_window(&url(PAGE), target.map(url).as_ref(), tap.as_ref())
        };
        let other = Some("https://other.example/offer");
        let button = || on(None, true, false);
        // What lists know, whatever was tapped.
        assert!(refuses(Some("https://popads.example/x"), button()));
        assert!(refuses(Some("https://banners.example/x"), button()));
        assert!(refuses(Some("https://banners.example/x"), None));
        // Signing in with another account, or paying.
        assert!(!refuses(other, button()));
        assert!(!refuses(None, button()));
        // Links that open in a tab of their own, directly or through a counter.
        assert!(!refuses(other, on(other, true, false)));
        assert!(!refuses(
            Some("https://banners.example/x"),
            on(Some("https://banners.example/x"), true, false)
        ));
        let counter = Some("https://out.example/?to=https://other.example/offer");
        assert!(!refuses(counter, on(other, true, false)));
        // An ad instead of the link, along with it, or for a tap on the page itself.
        assert!(refuses(other, on(Some("https://news.example/next"), true, false)));
        assert!(refuses(None, on(Some("https://news.example/next"), true, false)));
        assert!(refuses(other, on(None, true, true)));
        assert!(refuses(other, on(None, false, false)));
        // A site may open its own pages, and nothing is guessed without knowing the tap.
        assert!(!refuses(Some("https://login.news.example/"), on(None, false, false)));
        assert!(!refuses(other, None));
        let off = BrowserConfig { block_ads: false, ..Default::default() };
        blocker.shields().configure(&off);
        assert!(!refuses(Some("https://popads.example/x"), button()));
    }

    #[test]
    fn the_self_check_is_for_the_phone_itself() {
        let blocker = ContentBlocker::new();
        let here = url("http://127.0.0.1:8080/page");
        assert!(blocker.scripts(&here).contains("rustBrowserSelfCheck"));
        assert_eq!(blocker.procedures(&here).len(), 1);
        assert_eq!(blocker.scripts(&url(PAGE)), "");
        assert!(blocker.procedures(&url(PAGE)).is_empty());
    }
}
