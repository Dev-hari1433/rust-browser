//! The security boundary of reader mode.
//!
//! The reader page has the origin of the site it came from, so a script that slipped
//! through would act as that site. Only listed tags and attributes survive, and every
//! address is parsed and checked; the page's content security policy is a second lock
//! on the same door.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

use ammonia::Builder;
use url::Url;

/// Tags that structure text. None of them can load, run or submit anything, except
/// that `img` loads images and `a` can be tapped.
const TAGS: &[&str] = &[
    "a",
    "abbr",
    "article",
    "aside",
    "b",
    "bdi",
    "bdo",
    "blockquote",
    "br",
    "caption",
    "cite",
    "code",
    "col",
    "colgroup",
    "dd",
    "del",
    "details",
    "dfn",
    "div",
    "dl",
    "dt",
    "em",
    "figcaption",
    "figure",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "hr",
    "i",
    "img",
    "ins",
    "kbd",
    "li",
    "mark",
    "ol",
    "p",
    "pre",
    "q",
    "rp",
    "rt",
    "ruby",
    "s",
    "samp",
    "section",
    "small",
    "span",
    "strong",
    "sub",
    "summary",
    "sup",
    "table",
    "tbody",
    "td",
    "tfoot",
    "th",
    "thead",
    "time",
    "tr",
    "u",
    "ul",
    "var",
    "wbr",
];

/// Other unlisted tags are dropped but keep their text. These have content that is not
/// part of the article, or that a browser would not parse the way we did.
const TAGS_REMOVED_WITH_CONTENT: &[&str] = &[
    "script",
    "style",
    "template",
    "noscript",
    "iframe",
    "frame",
    "frameset",
    "noframes",
    "object",
    "embed",
    "applet",
    "svg",
    "math",
    "form",
    "button",
    "select",
    "textarea",
    "input",
    "datalist",
    "audio",
    "video",
    "canvas",
    "dialog",
    "title",
    "head",
    "xmp",
    "plaintext",
    "noembed",
    "marquee",
];

const ATTRIBUTES: &[(&str, &[&str])] = &[
    ("a", &["href"]),
    ("col", &["span"]),
    ("colgroup", &["span"]),
    ("img", &["src", "alt", "width", "height"]),
    ("li", &["value"]),
    ("ol", &["start", "reversed"]),
    ("td", &["colspan", "rowspan"]),
    ("th", &["colspan", "rowspan", "scope"]),
];

/// `id` is what makes links to footnotes work.
const ATTRIBUTES_OF_ALL: &[&str] = &["dir", "id", "lang", "title"];

/// Returns the safe part of `html`, with addresses resolved against `base`.
pub(crate) fn clean(html: &str, base: &Url) -> String {
    let set = |names: &[&'static str]| names.iter().copied().collect::<HashSet<_>>();
    let attributes: HashMap<_, _> =
        ATTRIBUTES.iter().map(|&(tag, names)| (tag, set(names))).collect();
    let base = base.clone();
    let mut builder = Builder::empty();
    builder
        .tags(set(TAGS))
        .clean_content_tags(set(TAGS_REMOVED_WITH_CONTENT))
        .tag_attributes(attributes)
        .generic_attributes(set(ATTRIBUTES_OF_ALL))
        // A first check by scheme. The filter below knows links from images.
        .url_schemes(set(&["http", "https", "mailto", "data"]))
        .link_rel(None)
        .attribute_filter(move |tag, attribute, value| match (tag, attribute) {
            ("a", "href") => link(value, &base).map(Cow::Owned),
            ("img", "src") => image(value, &base).map(Cow::Owned),
            _ => Some(Cow::Borrowed(value)),
        });
    builder.clean(html).to_string()
}

fn link(address: &str, base: &Url) -> Option<String> {
    let address = address.trim();
    // Stays inside the reader page, whatever address that is shown under.
    if address.starts_with('#') {
        return Some(address.to_owned());
    }
    let url = base.join(address).ok()?;
    matches!(url.scheme(), "http" | "https" | "mailto").then(|| url.into())
}

fn image(address: &str, base: &Url) -> Option<String> {
    let url = base.join(address.trim()).ok()?;
    let allowed = match url.scheme() {
        "http" | "https" => true,
        "data" => url.path().get(..6).is_some_and(|kind| kind.eq_ignore_ascii_case("image/")),
        _ => false,
    };
    allowed.then(|| url.into())
}

/// Makes plain text safe both between tags and inside quoted attributes.
pub(crate) fn escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&#39;"),
            c if c.is_control() => escaped.push(' '),
            c => escaped.push(c),
        }
    }
    escaped
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cleaned(html: &str) -> String {
        clean(html, &Url::parse("https://news.example/2024/story.html?p=1").unwrap())
    }

    #[test]
    fn hostile_markup_is_removed() {
        let cases = [
            ("a<script>alert(1)</script>b", "ab"),
            ("<p onclick=alert(1) style='position:fixed' class=x>t</p>", "<p>t</p>"),
            ("<img src=x.png onerror=alert(1)>", "<img src=\"https://news.example/2024/x.png\">"),
            ("<svg><script>alert(1)</script><a href='javascript:x'>t</a></svg>b", "b"),
            ("<math><mtext><style><img src onerror=alert(1)></style></mtext></math>b", "b"),
            ("<meta http-equiv=refresh content='0;url=//evil.example'>b", "b"),
            ("<base href='//evil.example'>b", "b"),
            ("<link rel=stylesheet href='//evil.example'>b", "b"),
            ("<style>*{}</style><style>@import '//evil.example'</style>b", "b"),
            ("</style></body></html><script>alert(1)</script>b", "b"),
            ("<form action='//evil.example'><input><button>Go</button></form>b", "b"),
            ("<iframe src='//evil.example' srcdoc='<script>'></iframe>b", "b"),
            ("<object data=x></object><embed src=x><video src=x></video>b", "b"),
            ("<!-- --!><script>alert(1)</script> -->b", " --&gt;b"),
            ("<x-widget onload=alert(1)>t</x-widget>", "t"),
        ];
        for (html, expected) in cases {
            assert_eq!(cleaned(html), expected, "{html}");
        }
    }

    #[test]
    fn links_lead_only_to_web_pages_and_mail() {
        let href = |address: &str| {
            let html = cleaned(&format!("<a href=\"{address}\">t</a>"));
            html.strip_prefix("<a href=\"").map(|rest| rest.split('"').next().unwrap().to_owned())
        };
        assert_eq!(href("other.html").as_deref(), Some("https://news.example/2024/other.html"));
        assert_eq!(href("//cdn.example/x").as_deref(), Some("https://cdn.example/x"));
        assert_eq!(href("?p=2").as_deref(), Some("https://news.example/2024/story.html?p=2"));
        assert_eq!(href("mailto:a@b.example").as_deref(), Some("mailto:a@b.example"));
        assert_eq!(href("#note-1").as_deref(), Some("#note-1"));
        for address in [
            "javascript:alert(1)",
            " JaVa\nScRiPt:alert(1)",
            "&#106;avascript&colon;alert(1)",
            "java&Tab;script:alert(1)",
            "&#1;javascript:alert(1)",
            "vbscript:x",
            "data:text/html,<script>alert(1)</script>",
            "file:///etc/passwd",
            "blob:https://news.example/1",
            "about:blank",
            "intent://x#Intent;end",
            "https://",
        ] {
            assert_eq!(href(address), None, "{address}");
        }
    }

    #[test]
    fn images_come_from_the_web_or_from_the_page_itself() {
        let has_source = |address: &str| cleaned(&format!("<img src='{address}'>")).contains("src");
        assert!(has_source("/a.png"));
        assert!(has_source("http://other.example/a.png"));
        assert!(has_source("data:image/png;base64,AAAA"));
        assert!(!has_source("data:text/html,x"));
        assert!(!has_source("data:é"));
        assert!(!has_source("javascript:alert(1)"));
        assert!(!has_source("file:///a.png"));
        assert_eq!(cleaned("<img srcset='x.png 2x' src=a.png>").matches("png").count(), 1);
    }

    #[test]
    fn cleaning_twice_changes_nothing() {
        // Output that parses differently the second time is how sanitisers get bypassed.
        for html in [
            "<table><a href=x><table><a href=y></table><td>z",
            "<p><b><i>x</b>y</i><div>z</p>",
            "<svg></p><style><a id=\"</style><img src=1 onerror=alert(1)>\">",
            "<math><mtext><table><mglyph><style><!--</style><img title=\"--&gt;&lt;img src=1 onerror=alert(1)&gt;\">",
            "<noscript><p title='</noscript><img src=1 onerror=alert(1)>'></noscript>",
            "<a title='\"><script>alert(1)</script>'>x</a>",
        ] {
            let once = cleaned(html);
            assert_eq!(cleaned(&once), once, "{html}");
            assert!(!once.contains("<script") && !once.contains(" onerror=\""), "{once}");
        }
    }

    #[test]
    fn escaped_text_cannot_leave_its_place() {
        assert_eq!(escape("<b a=\"'\">&\0"), "&lt;b a=&quot;&#39;&quot;&gt;&amp; ");
    }
}
