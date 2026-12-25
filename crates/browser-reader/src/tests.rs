//! Whole pages in, whole pages out.

use super::*;

const SAMPLE: &str = include_str!("../testdata/article.html");

fn url() -> Url {
    Url::parse("https://www.harbour-times.example/science/tides/story.html").unwrap()
}

fn light(html: &str) -> Result<ReaderPage, ReaderError> {
    render(html, &url(), ReaderTheme::Light)
}

const SENTENCE: &str = "The keepers wrote down the height of the water every hour, day and night, \
                        and nobody thought much of it until the third winter had passed. ";

/// A page whose article is long enough to be found, with `extra` in the middle of it.
fn page_with(extra: &str) -> String {
    let paragraph = format!("<p>{}</p>", SENTENCE.repeat(4));
    format!(
        "<html lang=en><head><title>Tides</title></head><body><article>{paragraph}{extra}\
         {paragraph}{paragraph}</article></body></html>"
    )
}

/// Library code that recurses must fit the small stacks of worker threads.
fn on_a_small_stack<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(2 * 1024 * 1024).spawn(work).unwrap().join().unwrap()
}

#[test]
fn the_article_is_kept_and_its_surroundings_are_not() {
    let page = light(SAMPLE).unwrap();
    assert_eq!(page.title, "The lighthouse that measured the sea");
    for kept in [
        "For a hundred and forty years",
        "Three keepers, one notebook",
        "def mean_level(readings):",
        "Highest tide",
        "The gauge room in 1911",
        "Marta Lindqvist",
        "Harbour Times",
        "min read",
    ] {
        assert!(page.html.contains(kept), "missing: {kept}");
    }
    for dropped in [
        "Subscribe now",
        "Buy cheap flights",
        "Most read",
        "Accept all cookies",
        "All rights reserved",
        "Leave a comment",
        "trackPageview",
        "sidebar",
    ] {
        assert!(!page.html.contains(dropped), "still there: {dropped}");
    }
    assert!((350..900).contains(&page.word_count), "{}", page.word_count);
    assert!(page.html.starts_with("<!DOCTYPE html>\n<html lang=\"en-GB\""));
    // The page's own headline would repeat ours.
    assert_eq!(page.html.matches("The lighthouse that measured the sea").count(), 2);
}

#[test]
fn addresses_are_resolved_and_lazy_images_are_loaded() {
    let html = light(SAMPLE).unwrap().html;
    for address in [
        "href=\"https://www.harbour-times.example/science/archive/1911.html\"",
        "href=\"https://tides.example/data\"",
        "src=\"https://www.harbour-times.example/science/tides/img/gauge-room.jpg\"",
        "src=\"https://cdn.example/chart-1200.png\"",
        "href=\"#note-1\"",
        "id=\"note-1\"",
    ] {
        assert!(html.contains(address), "missing: {address}");
    }
}

#[test]
fn a_base_element_changes_where_addresses_lead_but_not_their_scheme() {
    let page = page_with("<p>See <a href=x.html>the other page</a> for more of the same.</p>");
    let with_base =
        |base: &str| light(&page.replace("<title>", &format!("<base href='{base}'><title>")));
    let html = with_base("//mirror.example/a/").unwrap().html;
    assert!(html.contains("href=\"https://mirror.example/a/x.html\""));
    let html = with_base("javascript:alert(1)//").unwrap().html;
    assert!(html.contains("href=\"https://www.harbour-times.example/science/tides/x.html\""));
}

#[test]
fn nothing_hostile_survives() {
    let hostile = "<p>Before.</p><script>alert(1)</script><img src=x onerror=alert(1)>\
        <p onmouseover=alert(1) style=\"position:fixed;top:0\">Middle of the hostile part.</p>\
        <p><a href='javascript:alert(1)'>a link with code in it</a></p>\
        <p><a href=' java&#10;script:alert(1)'><b>another</b> <i>one</i></a></p>\
        <svg onload=alert(1)><script>alert(1)</script><foreignObject><iframe></iframe></svg>\
        <meta http-equiv=refresh content='0;url=https://evil.example/'>\
        <base href='https://evil.example/'><link rel=stylesheet href='https://evil.example/'>\
        <style>body{display:none}</style></style></main><script>alert(1)</script>\
        <form action='https://evil.example/'><input name=password><button>Go</button></form>\
        <iframe src='https://www.youtube.com/embed/x'></iframe>\
        <noscript><img src=x onerror=alert(1)></noscript><p>After.</p>";
    let page = light(&page_with(hostile)).unwrap();
    let body = page.html.split_once("</head>").unwrap().1;
    for bad in [
        "<script",
        "alert(1)",
        "onerror",
        "onmouse",
        "onload",
        "style=",
        "javascript",
        "<svg",
        "<meta",
        "<base",
        "<link",
        "<style",
        "<form",
        "<input",
        "<button",
        "<iframe",
        "evil",
        "youtube",
    ] {
        assert!(!body.contains(bad), "{bad} in {body}");
    }
    assert!(body.contains("After."));
    assert!(page.html.contains(
        "<meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; \
         img-src http: https: data:; style-src 'unsafe-inline'\">"
    ));
}

#[test]
fn title_byline_and_site_name_are_escaped() {
    let attack = "&lt;/title&gt;&lt;/style&gt;&lt;script&gt;alert(1)&lt;/script&gt;";
    let head = format!(
        "<meta name=author content=\"Ann {attack}\"><meta property='og:site_name' \
         content=\"Site {attack}\"><meta property='og:title' content=\"Tides {attack}\"><title>"
    );
    let page = light(&page_with("").replace("<title>", &head)).unwrap();
    assert!(!page.html.contains("<script"));
    assert_eq!(page.html.matches("</title>").count(), 1);
    assert_eq!(page.html.matches("</style>").count(), 1);
    for name in ["Ann &lt;/title", "Site &lt;/title", "Tides &lt;/title"] {
        assert!(page.html.contains(name), "{name}");
    }
    assert!(page.title.starts_with("Tides </title>"), "{}", page.title);
}

#[test]
fn right_to_left_articles_stay_right_to_left() {
    let text = "كان الحراس يسجلون ارتفاع الماء كل ساعة، ليلا ونهارا، ولم يفكر أحد في الأمر كثيرا. ";
    let paragraph = format!("<p>{}</p>", text.repeat(4));
    let article = format!("<title>المد</title><body><article>{}</article>", paragraph.repeat(4));
    let declared = light(&format!("<html lang=ar dir=RTL>{article}")).unwrap();
    assert!(declared.html.contains("<html lang=\"ar\" dir=\"rtl\">"));
    let undeclared = light(&article).unwrap();
    assert!(undeclared.html.contains("<html dir=\"rtl\">"));
    assert!(!light(&page_with("")).unwrap().html.contains("dir=\"rtl\""));
}

#[test]
fn chinese_articles_are_long_enough_without_spaces() {
    let paragraph = format!("<p>{}</p>", "守塔人每小时记录一次水位，日夜不停。".repeat(12));
    let page = light(&format!("<html lang=zh><body><article>{}", paragraph.repeat(4))).unwrap();
    assert_eq!(page.word_count, 16 * 12 * 4);
}

#[test]
fn pages_without_an_article_are_refused() {
    let links = "<li><a href=/x>A headline about something that happened somewhere</a></li>";
    for html in [
        String::new(),
        "<html><body></body></html>".into(),
        "<p>Not found.</p>".into(),
        "just a few words".into(),
        format!("<ul>{}</ul>", links.repeat(60)),
        "<form><input name=q><button>Search</button></form>".into(),
        "<script>app()</script><div id=root></div>".into(),
    ] {
        assert_eq!(light(&html), Err(ReaderError::NoArticle), "{html:.60}");
    }
}

#[test]
fn oversized_pages_are_refused() {
    let html = " ".repeat(MAX_INPUT_BYTES + 1);
    assert_eq!(light(&html), Err(ReaderError::TooLarge));
}

#[test]
fn extreme_nesting_is_refused_without_exhausting_the_stack() {
    on_a_small_stack(|| {
        for tag in ["div", "b", "table><tr><td", "ul><li", "svg><g", "template", "font", "button"] {
            let html = page_with(&format!("<{tag}>").repeat(100_000));
            let result = light(&html);
            assert!(!matches!(result, Err(ReaderError::TooLarge)), "{tag}");
            if tag != "button" {
                assert_eq!(result, Err(ReaderError::TooComplex), "{tag}");
            }
        }
    });
}

#[test]
fn the_deepest_accepted_page_fits_a_small_stack() {
    on_a_small_stack(|| {
        for tag in ["div", "span", "blockquote", "section", "i"] {
            let depth = dom::MAX_DEPTH - 20;
            let nested = format!(
                "{}<p>{SENTENCE}</p>{}",
                format!("<{tag}>").repeat(depth),
                format!("</{tag}>").repeat(depth)
            );
            assert!(light(&page_with(&nested)).is_ok(), "{tag}");
        }
    });
}

#[test]
fn deeply_nested_structured_data_is_ignored() {
    on_a_small_stack(|| {
        let data = format!(
            "<script type=application/ld+json>{}</script><title>",
            "{\"@graph\":[".repeat(100_000)
        );
        assert!(light(&page_with("").replace("<title>", &data)).is_ok());
    });
}

#[test]
fn random_input_never_panics() {
    // Fragments chosen to reach the odd corners of the parser and the sanitiser.
    const PIECES: &[&str] = &[
        "<",
        ">",
        "</",
        "/>",
        "\"",
        "'",
        "=",
        "&",
        "&#",
        "&lt;",
        ";",
        "\0",
        "\u{feff}",
        "é",
        "漢",
        " ",
        "\n",
        "<!--",
        "-->",
        "<![CDATA[",
        "]]>",
        "<!DOCTYPE",
        "<div",
        "<p>",
        "</p>",
        "<table>",
        "<tr>",
        "<td colspan=99999999999>",
        "</table>",
        "<a href=",
        "javascript:",
        "<img srcset=",
        "<img data-src=x.png>",
        "<svg>",
        "</svg>",
        "<math>",
        "<style>",
        "</style>",
        "<script>",
        "</script>",
        "<template>",
        "</template>",
        "<select>",
        "<option>",
        "<frameset>",
        "<b>",
        "</b>",
        "<i>",
        "<form>",
        "<br>",
        "<li>",
        "<h1>",
        "<title>",
        "<base href='http://['>",
        "<html lang=x dir=rtl>",
        "<body>",
        "</body>",
        "</html>",
        "<article>",
        "<noscript>",
        "<script type=application/ld+json>{\"@context\":\"https://schema.org\",\"@type\":",
        "<meta property=og:title content=",
        "<figure class=lazy data-src=a.jpg>",
        SENTENCE,
        SENTENCE,
        SENTENCE,
    ];
    on_a_small_stack(|| {
        // Called past the panic guard, so that a panic fails the test.
        let mut state = 0x2545_f491_4f6c_dd1d_u64;
        let mut next = |limit: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            usize::try_from(state >> 33).unwrap() % limit
        };
        let mut found = 0;
        for _ in 0..1500 {
            let html: String = (0..next(150)).map(|_| PIECES[next(PIECES.len())]).collect();
            if let Ok(article) = article::extract(&html, &url()) {
                found += 1;
                let page = template::page(&article, ReaderTheme::System);
                assert!(!page.contains("<script") && !page.contains("<svg"), "{html}");
            }
        }
        assert!(found > 100, "only {found} inputs reached the sanitiser");
    });
}

#[test]
fn tables_code_and_images_cannot_widen_the_page() {
    let html = light(SAMPLE).unwrap().html;
    for rule in ["img{max-width:100%", "pre{overflow-x:auto", "table{display:block;max-width:100%"]
    {
        assert!(html.contains(rule), "{rule}");
    }
}
