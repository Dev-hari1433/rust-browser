//! Turns a page into one file that shows the same without a network.
//!
//! The page comes as the engine shows it, so whatever scripts put there is in it. Its
//! scripts are gone from the copy, as are forms, frames and everything else that
//! would need the site. Style sheets, pictures and fonts are written into the file.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::time::Duration;

use base64::Engine as _;
use base64::prelude::BASE64_STANDARD;
use browser_reader::ReaderError;
use bytes::Bytes;
use dom_query::Selection;
use futures_util::stream::{self, StreamExt};
use http::header::CONTENT_TYPE;
use thiserror::Error;
use tokio::time::{Instant, timeout_at};
use url::Url;

use crate::client::{HttpClient, HttpError, read_body};
use crate::css;
use crate::policy::{Decision, PolicyEngine};
use crate::request::{RequestInfo, ResourceKind};

const MAX_PAGE: usize = 16 * 1024 * 1024;
const MAX_RESOURCE: usize = 8 * 1024 * 1024;
/// All downloads together. As text in the file they take a third more.
const MAX_TOTAL: usize = 40 * 1024 * 1024;
/// The same picture is written wherever the page shows it.
const MAX_FILE: usize = 80 * 1024 * 1024;
const MAX_RESOURCES: usize = 400;
const PARALLEL: usize = 6;
/// How deep style sheets may import each other.
const MAX_IMPORTS: usize = 4;
/// Whatever has not arrived by then is missing from the copy.
const TIME: Duration = Duration::from_secs(45);

/// Nothing in the file may reach the network or run, whatever was overlooked.
const POLICY: &str = "default-src 'none'; img-src data:; media-src data:; \
                      font-src data:; style-src 'unsafe-inline' data:; form-action 'none'";

const REMOVED: &str = "script, noscript, iframe, frame, frameset, object, embed, applet, portal, \
                       template, base, picture > source, video > source, audio, track, \
                       meta[http-equiv], meta[charset], \
                       link:not([rel~=stylesheet]), link[rel~=alternate], link[disabled]";

#[derive(Debug, Error)]
pub enum ArchiveError {
    #[error("the page is too large to be saved")]
    TooLarge,
    #[error("the page is too complex to be saved")]
    TooComplex(#[from] ReaderError),
    #[error("saving the page failed: {0}")]
    Failed(String),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Archive {
    /// A complete document.
    pub html: String,
    /// Pictures, fonts and style sheets that are not in the file, because they were
    /// blocked, too large or not available.
    pub missing: usize,
}

/// Saves `html`, the current state of the page at `url`. Everything it needs is loaded
/// under the same rules as when the page was open.
pub async fn archive(
    client: &HttpClient,
    policy: &PolicyEngine,
    html: String,
    url: &Url,
    private: bool,
) -> Result<Archive, ArchiveError> {
    if html.len() > MAX_PAGE {
        return Err(ArchiveError::TooLarge);
    }
    let page = url.clone();
    let prepared = on_worker(move || prepare(&html, &page)).await??;
    let mut loader = Loader {
        client,
        policy,
        page: url,
        private,
        deadline: Instant::now() + TIME,
        requested: BTreeSet::new(),
        loaded: HashMap::new(),
        total: 0,
    };
    loader.load(prepared.resources.clone()).await;
    // Style sheets lead to more style sheets, and to pictures and fonts.
    for _ in 0..MAX_IMPORTS {
        let found = loader.found_in_styles();
        if !loader.load(found).await {
            break;
        }
    }
    let missing = loader.requested.len() - loader.loaded.len();
    let loaded = loader.loaded;
    let html = on_worker(move || finish(&prepared, &loaded)).await?;
    if html.len() > MAX_FILE { Err(ArchiveError::TooLarge) } else { Ok(Archive { html, missing }) }
}

async fn on_worker<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, ArchiveError> {
    tokio::task::spawn_blocking(work).await.map_err(|error| ArchiveError::Failed(error.to_string()))
}

/// Address and kind of everything a page needs.
type Resources = BTreeMap<Url, Kind>;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Kind {
    Style,
    Image,
    Font,
}

#[derive(Clone, Debug)]
struct Loaded {
    kind: Kind,
    /// Where it came from in the end, which relative addresses in it refer to.
    url: Url,
    content_type: String,
    body: Bytes,
}

struct Loader<'a> {
    client: &'a HttpClient,
    policy: &'a PolicyEngine,
    page: &'a Url,
    private: bool,
    deadline: Instant,
    requested: BTreeSet<Url>,
    loaded: HashMap<Url, Loaded>,
    total: usize,
}

impl Loader<'_> {
    /// Loads what is new, and returns whether anything was.
    async fn load(&mut self, resources: Resources) -> bool {
        let room = MAX_RESOURCES.saturating_sub(self.requested.len());
        let new: Vec<(Url, Kind)> = resources
            .into_iter()
            .filter(|(url, _)| !self.requested.contains(url))
            .take(room)
            .collect();
        self.requested.extend(new.iter().map(|(url, _)| url.clone()));
        let any = !new.is_empty();
        let mut downloads = stream::iter(new)
            .map(|(url, kind)| {
                let download = fetch(self.client, self.policy, self.page, self.private, url, kind);
                timeout_at(self.deadline, download)
            })
            .buffer_unordered(PARALLEL);
        let mut done = Vec::new();
        while let Some(result) = downloads.next().await {
            if let Ok(Some((url, loaded))) = result
                && self.total + loaded.body.len() <= MAX_TOTAL
            {
                self.total += loaded.body.len();
                done.push((url, loaded));
            }
        }
        drop(downloads);
        self.loaded.extend(done);
        any
    }

    fn found_in_styles(&self) -> Resources {
        let mut found = Resources::new();
        for style in self.loaded.values().filter(|loaded| loaded.kind == Kind::Style) {
            collect(&String::from_utf8_lossy(&style.body), &style.url, &mut found);
        }
        found
    }
}

async fn fetch(
    client: &HttpClient,
    policy: &PolicyEngine,
    page: &Url,
    private: bool,
    asked: Url,
    kind: Kind,
) -> Option<(Url, Loaded)> {
    let request = |url: Url, is_redirect| RequestInfo {
        kind: match kind {
            Kind::Style => ResourceKind::Style,
            Kind::Image => ResourceKind::Image,
            Kind::Font => ResourceKind::Font,
        },
        initiator: Some(page.clone()),
        page: Some(page.clone()),
        is_redirect,
        private,
        ..RequestInfo::document(url)
    };
    let url = match policy.decide(&request(asked.clone(), false)) {
        Decision::Allow => asked.clone(),
        Decision::Upgrade(url) | Decision::Clean(url) => url,
        Decision::Block(_) | Decision::Substitute(..) => return None,
    };
    let load = async {
        let (url, response) = client.get_with_address(&url, []).await?;
        if !response.status().is_success() {
            return Err(HttpError::Status(response.status()));
        }
        let content_type = response
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.split(';').next())
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase();
        Ok((url, content_type, read_body(response, MAX_RESOURCE).await?))
    };
    let (url, content_type, body) = load.await.ok()?;
    // Redirects are followed without asking, so the end of the way is judged here.
    if matches!(policy.evaluate(&request(url.clone(), true)), Decision::Block(_)) {
        return None;
    }
    let content_type = usable_type(kind, &content_type, &url)?;
    Some((asked, Loaded { kind, url, content_type, body }))
}

/// What to call the data in the file, or `None` if it is not what was asked for.
fn usable_type(kind: Kind, content_type: &str, url: &Url) -> Option<String> {
    let extension = || url.path().rsplit_once('.').map(|(_, end)| end.to_ascii_lowercase());
    let is_vague = matches!(
        content_type,
        "" | "application/octet-stream" | "binary/octet-stream" | "text/plain"
    );
    let fits = match kind {
        Kind::Style => content_type == "text/css" || is_vague,
        Kind::Image => content_type.starts_with("image/"),
        Kind::Font => {
            content_type.starts_with("font/")
                || content_type.starts_with("application/font")
                || content_type.starts_with("application/x-font")
        }
    };
    if fits {
        let is_plain = content_type
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'/' | b'-' | b'+' | b'.'));
        return is_plain.then(|| content_type.to_owned());
    }
    let known = match (kind, extension()?.as_str()) {
        _ if !is_vague => return None,
        (Kind::Image, "png") => "image/png",
        (Kind::Image, "jpg" | "jpeg") => "image/jpeg",
        (Kind::Image, "gif") => "image/gif",
        (Kind::Image, "webp") => "image/webp",
        (Kind::Image, "svg") => "image/svg+xml",
        (Kind::Image, "ico") => "image/x-icon",
        (Kind::Font, "woff2") => "font/woff2",
        (Kind::Font, "woff") => "font/woff",
        (Kind::Font, "ttf") => "font/ttf",
        (Kind::Font, "otf") => "font/otf",
        _ => return None,
    };
    Some(known.to_owned())
}

/// The page without what cannot work, with complete addresses.
struct Prepared {
    html: String,
    url: Url,
    resources: Resources,
}

fn web_url(base: &Url, address: &str) -> Option<Url> {
    let mut url = base.join(address.trim()).ok()?;
    url.set_fragment(None);
    matches!(url.scheme(), "http" | "https").then_some(url)
}

/// Notes down everything that a style sheet loads.
fn collect(css: &str, base: &Url, resources: &mut Resources) {
    for reference in css::references(css) {
        if let Some(url) = web_url(base, &reference.url) {
            let kind = match reference.import {
                Some(_) => Kind::Style,
                None => kind_of_reference(&url),
            };
            resources.entry(url).or_insert(kind);
        }
    }
}

fn kind_of_reference(url: &Url) -> Kind {
    let path = url.path().to_ascii_lowercase();
    let is_font = [".woff2", ".woff", ".ttf", ".otf", ".eot"].iter().any(|end| path.ends_with(end));
    if is_font { Kind::Font } else { Kind::Image }
}

/// Attributes that show a picture.
const PICTURES: [(&str, &str); 5] = [
    ("img", "src"),
    ("input[type=image]", "src"),
    ("video", "poster"),
    ("image", "href"),
    ("[background]", "background"),
];

fn prepare(html: &str, url: &Url) -> Result<Prepared, ArchiveError> {
    let document = browser_reader::parse(html)?;
    let base = document
        .select("base[href]")
        .attr("href")
        .and_then(|href| url.join(&href).ok())
        .unwrap_or_else(|| url.clone());
    for image in document.select("img").iter() {
        if let Some(source) = best_source(&image) {
            image.set_attr("src", &source);
        }
        image.remove_attrs(&["srcset", "sizes", "loading", "crossorigin", "integrity"]);
    }
    document.select(REMOVED).remove();

    let mut resources = Resources::new();
    for node in document.select("*").nodes() {
        for attribute in node.attrs() {
            let name = &attribute.name.local;
            let unsafe_name = name.len() > 2 && name[..2].eq_ignore_ascii_case("on");
            if unsafe_name || matches!(&**name, "action" | "formaction" | "ping" | "srcdoc") {
                node.remove_attr(name);
            }
        }
    }
    for link in document.select("a[href], area[href]").iter() {
        let href = link.attr("href").unwrap_or_default();
        if href.starts_with('#') {
            continue;
        }
        match base.join(&href) {
            Ok(target) if matches!(target.scheme(), "http" | "https" | "mailto" | "tel") => {
                link.set_attr("href", target.as_str());
            }
            _ => link.remove_attr("href"),
        }
    }
    for media in document.select("video").iter() {
        media.remove_attrs(&["src", "autoplay"]);
    }
    for (selector, name) in PICTURES {
        for element in document.select(selector).iter() {
            let address = element.attr(name).unwrap_or_default();
            if address.trim_start().starts_with("data:") {
                continue;
            }
            match web_url(&base, &address) {
                Some(url) => {
                    element.set_attr(name, url.as_str());
                    resources.entry(url).or_insert(Kind::Image);
                }
                None => element.remove_attr(name),
            }
        }
    }
    for style in document.select("link[rel~=stylesheet]").iter() {
        match style.attr("href").and_then(|href| web_url(&base, &href)) {
            Some(url) => {
                style.set_attr("href", url.as_str());
                resources.insert(url, Kind::Style);
            }
            None => style.remove(),
        }
    }
    for style in document.select("style").iter() {
        let css = absolute(&style.text(), &base);
        collect(&css, &base, &mut resources);
        style.set_text(&css);
    }
    for element in document.select("[style]").iter() {
        let css = absolute(&element.attr("style").unwrap_or_default(), &base);
        collect(&css, &base, &mut resources);
        element.set_attr("style", &css);
    }
    Ok(Prepared { html: document.html().to_string(), url: url.clone(), resources })
}

/// The address of a picture, also where a script would only set it later.
fn best_source(image: &Selection<'_>) -> Option<String> {
    let given = |name| image.attr(name).filter(|value| !value.trim().is_empty());
    let source = given("src").filter(|source| !source.trim_start().starts_with("data:"));
    let candidates = || given("srcset").or_else(|| given("data-srcset"));
    source
        .or_else(|| given("data-src"))
        .or_else(|| given("data-original"))
        .map(|source| source.to_string())
        .or_else(|| {
            let candidates = candidates()?;
            let first = candidates.trim_start().split([' ', '\n', '\t']).next()?;
            Some(first.trim_end_matches(',').to_owned())
        })
}

/// A style sheet with complete addresses.
fn absolute(css: &str, base: &Url) -> String {
    css::replace(css, |reference| {
        let url = match reference.url.starts_with(['#']) || reference.url.starts_with("data:") {
            true => reference.url.clone(),
            false => web_url(base, &reference.url).map(String::from).unwrap_or_default(),
        };
        match &reference.import {
            Some(conditions) => format!("@import url({}) {conditions};", quoted(&url)),
            None => format!("url({})", quoted(&url)),
        }
    })
}

fn quoted(text: &str) -> String {
    let mut quoted = String::with_capacity(text.len() + 2);
    quoted.push('"');
    for character in text.chars() {
        match character {
            '"' => quoted.push_str("\\22 "),
            '\\' => quoted.push_str("\\5c "),
            '<' => quoted.push_str("\\3c "),
            '\n' | '\r' | '\u{c}' => {}
            _ => quoted.push(character),
        }
    }
    quoted.push('"');
    quoted
}

/// Writes everything that was loaded into the page.
fn finish(prepared: &Prepared, loaded: &HashMap<Url, Loaded>) -> String {
    let writer = Writer { loaded, room: MAX_FILE.saturating_sub(prepared.html.len()).into() };
    let document = dom_query::Document::from(prepared.html.as_str());
    for style in document.select("link[rel~=stylesheet]").iter() {
        let sheet = style.attr("href").and_then(|href| loaded.get(&Url::parse(&href).ok()?));
        let Some(sheet) = sheet else {
            style.remove();
            continue;
        };
        let css = writer.style(sheet, 0);
        let media = style.attr("media").filter(|media| !media.is_empty());
        // Replaced as an element first, so that its text needs no escaping as HTML.
        style.replace_with_html("<style data-saved></style>");
        let element = document.select_single("style[data-saved]");
        element.remove_attr("data-saved");
        if let Some(media) = media {
            element.set_attr("media", &media);
        }
        element.set_attr("data-done", "");
        element.set_text(&css);
    }
    for style in document.select("style:not([data-done])").iter() {
        style.set_text(&writer.css(&style.text(), &prepared.url, 0));
    }
    for style in document.select("style[data-done]").iter() {
        style.remove_attr("data-done");
    }
    for element in document.select("[style]").iter() {
        let css = element.attr("style").unwrap_or_default();
        element.set_attr("style", &writer.css(&css, &prepared.url, 0));
    }
    for (selector, name) in PICTURES {
        for element in document.select(selector).iter() {
            let address = element.attr(name).unwrap_or_default();
            if address.trim_start().starts_with("data:") {
                continue;
            }
            match Url::parse(&address).ok().and_then(|url| writer.data(&url)) {
                Some(data) => element.set_attr(name, &data),
                None => element.remove_attr(name),
            }
        }
    }
    document.select_single("head").prepend_html(format!(
        "<meta charset=\"utf-8\"><meta http-equiv=\"Content-Security-Policy\" content=\"{POLICY}\">"
    ));
    document.html().to_string()
}

struct Writer<'a> {
    loaded: &'a HashMap<Url, Loaded>,
    /// How many more bytes the file may have.
    room: std::cell::Cell<usize>,
}

impl Writer<'_> {
    fn data(&self, url: &Url) -> Option<String> {
        let loaded = self.loaded.get(url).filter(|loaded| loaded.kind != Kind::Style)?;
        let room = self.room.get().checked_sub(loaded.body.len().div_ceil(3) * 4 + 64)?;
        self.room.set(room);
        Some(format!(
            "data:{};base64,{}",
            loaded.content_type,
            BASE64_STANDARD.encode(&loaded.body)
        ))
    }

    fn style(&self, sheet: &Loaded, depth: usize) -> String {
        let text = String::from_utf8_lossy(&sheet.body);
        let text = text.trim_start_matches('\u{feff}');
        let Some(room) = self.room.get().checked_sub(text.len()) else { return String::new() };
        self.room.set(room);
        self.css(text, &sheet.url, depth)
    }

    fn css(&self, css: &str, base: &Url, depth: usize) -> String {
        let css = css::replace(css, |reference| {
            if reference.url.starts_with('#') || reference.url.starts_with("data:") {
                return match &reference.import {
                    Some(_) => String::new(),
                    None => format!("url({})", quoted(&reference.url)),
                };
            }
            let url = web_url(base, &reference.url);
            let Some(conditions) = &reference.import else {
                let data = url.and_then(|url| self.data(&url)).unwrap_or_else(|| "data:,".into());
                return format!("url(\"{data}\")");
            };
            let sheet = url.and_then(|url| self.loaded.get(&url));
            let Some(sheet) =
                sheet.filter(|sheet| sheet.kind == Kind::Style && depth < MAX_IMPORTS)
            else {
                return String::new();
            };
            let imported = self.style(sheet, depth + 1);
            // Layers and `supports()` cannot be kept; most browsers ignore them anyway.
            let has_media = !conditions.is_empty()
                && !conditions.contains("layer")
                && !conditions.contains("supports");
            if has_media { format!("@media {conditions} {{{imported}\n}}") } else { imported }
        });
        // Text that ends a `<style>` element would turn the rest into markup.
        css.replace("</", "<\\/")
    }
}

#[cfg(test)]
mod tests {
    use browser_core::BrowserConfig;
    use http::Response;
    use http_body_util::Full;

    use super::*;
    use crate::testing::{client, http_server};

    fn prepared(html: &str) -> Prepared {
        prepare(html, &Url::parse("https://site.example/dir/page").unwrap()).unwrap()
    }

    fn addresses(resources: &Resources) -> Vec<&str> {
        resources.keys().map(Url::as_str).collect()
    }

    #[test]
    fn nothing_active_survives() {
        let page = prepared(
            "<head><base href='/base/'><meta http-equiv=refresh content='0;url=/x'>\
             <script>x()</script><link rel=preload href=x></head>\
             <body onload='x()'><iframe src=x></iframe><noscript>no</noscript>\
             <form action=/send><button formaction=/x onclick='y()'>go</button></form>\
             <a href='javascript:x()'>js</a><a href='next'>next</a><a href='#top'>top</a>",
        );
        for gone in
            ["script", "refresh", "preload", "iframe", "onload", "onclick", "action", "<base"]
        {
            assert!(!page.html.contains(gone), "{gone} in {}", page.html);
        }
        assert!(page.html.contains("https://site.example/base/next"));
        assert!(page.html.contains("href=\"#top\""));
        assert!(page.resources.is_empty());
    }

    #[test]
    fn finds_what_the_page_needs() {
        let page = prepared(
            "<link rel=stylesheet href=a.css><style>p{background:url(b.png)}</style>\
             <img src=c.png><img src='data:image/gif;base64,R0' data-src=/lazy.png>\
             <img srcset='d.png 1x, e.png 2x'><p style='background:url(f.png)'>",
        );
        assert_eq!(
            addresses(&page.resources),
            [
                "https://site.example/dir/a.css",
                "https://site.example/dir/b.png",
                "https://site.example/dir/c.png",
                "https://site.example/dir/d.png",
                "https://site.example/dir/f.png",
                "https://site.example/lazy.png",
            ]
        );
    }

    #[tokio::test]
    async fn the_copy_needs_no_network() {
        let server = http_server(|request| async move {
            let (content_type, body) = match request.uri().path() {
                "/main.css" => {
                    ("text/css", "@import 'more/x.css' print;p{background:url(i/p.png)}")
                }
                "/more/x.css" => {
                    ("text/css", "@import '../main.css';@font-face{src:url(f.woff2)}/*</style>*/")
                }
                "/i/p.png" => ("image/png", "PNG"),
                "/more/f.woff2" => ("application/octet-stream", "FONT"),
                "/fake.png" => ("text/html", "<script>"),
                _ => return Response::builder().status(404).body(Full::default()).unwrap(),
            };
            let response = Response::builder().header(CONTENT_TYPE, content_type);
            response.body(Full::new(Bytes::from(body))).unwrap()
        })
        .await;
        let html = "<title>T &amp; T</title><link rel=stylesheet href=main.css media=screen>\
                    <style>b{color:red}</style><img src=i/p.png><img src=gone.png><img src=fake.png>\
                    <p>text";
        let policy = PolicyEngine::from_config(&BrowserConfig::default());
        let saved =
            archive(&client(), &policy, html.into(), &server.join("page").unwrap(), false).await;
        let Archive { html, missing } = saved.unwrap();
        assert_eq!(missing, 2, "one is gone and one is not a picture");
        assert!(html.contains("<title>T &amp; T</title>"), "{html}");
        assert!(html.contains("<img src=\"data:image/png;base64,UE5H\">"), "{html}");
        assert!(html.contains("url(\"data:font/woff2;base64,Rk9OVA==\")"), "{html}");
        assert!(html.contains("@media print {"), "{html}");
        assert!(html.contains("<style media=\"screen\">"), "{html}");
        assert!(html.contains("b{color:red}") && html.contains("Content-Security-Policy"));
        assert_eq!(html.matches("</style>").count(), html.matches("<style").count());
        assert!(!html.contains("127.0.0.1") && !html.contains("http:"), "{html}");
    }

    #[tokio::test]
    async fn blocked_resources_are_not_loaded() {
        let config =
            BrowserConfig { blocked_hosts: vec!["ads.example".into()], ..Default::default() };
        let policy = PolicyEngine::from_config(&config);
        let html = "<img src='https://ads.example/x.png'><img src='http://192.168.1.1/x.png'>";
        let url = Url::parse("https://site.example/").unwrap();
        let saved = archive(&client(), &policy, html.into(), &url, false).await.unwrap();
        assert_eq!((saved.missing, policy.stats().blocked), (2, 2));
        assert!(!saved.html.contains("src="));
        let huge = "x".repeat(MAX_PAGE + 1);
        let refused = archive(&client(), &policy, huge, &url, false).await;
        assert!(matches!(refused, Err(ArchiveError::TooLarge)));
    }
}
