//! Decides which addresses belong in the browser, which may be offered to another
//! app, and which a page must not reach at all.

use percent_encoding::percent_decode_str;
use url::Url;

/// Links are page input that is kept in memory and shown in a dialog. Longer ones
/// also risk Android's limit on what one app can send another.
const MAX_LINK_BYTES: usize = 8 * 1024;
const MAX_DISPLAY_CHARS: usize = 200;

const INTENT_MARKER: &str = "#Intent;";

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Navigation {
    /// The engine loads it.
    Web,
    /// For another app, once the user agrees.
    External(ExternalLink),
    /// Unknown, internal to the engine, or a way to reach private data.
    Refused,
}

/// A link that passed the checks. For `intent:` links the app that starts the
/// intent must still drop any flags it carries and add `CATEGORY_BROWSABLE`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ExternalLink {
    pub url: Url,
    pub scheme: String,
    /// Page to open instead if no app can handle the link. Only `http(s)`.
    pub fallback: Option<Url>,
}

pub fn classify(url: &Url) -> Navigation {
    let fallback = match url.scheme() {
        // `javascript:` runs with the rights of the page that contains the link.
        "http" | "https" | "about" | "data" | "blob" | "javascript" => return Navigation::Web,
        _ if url.as_str().len() > MAX_LINK_BYTES => return Navigation::Refused,
        "intent" => match check_intent(url) {
            Some(intent) => intent.fallback,
            None => return Navigation::Refused,
        },
        // Payments, messengers, maps: every app may have a scheme of its own.
        scheme if is_allowed_target(scheme) => None,
        _ => return Navigation::Refused,
    };
    let scheme = url.scheme().to_owned();
    Navigation::External(ExternalLink { url: url.clone(), scheme, fallback })
}

impl ExternalLink {
    /// What the confirmation shows: the phone number, address, or the app that an
    /// `intent:` link asks for. Holds no characters that could disguise it.
    pub fn display(&self) -> String {
        let text = self.url.as_str();
        let target = text.split_once(':').map_or(text, |(_, rest)| rest);
        let target = target.strip_prefix("//").unwrap_or(target);
        let shown = match self.scheme.as_str() {
            "intent" => check_intent(&self.url).and_then(|intent| intent.package),
            // The rest is the text of the message.
            "tel" | "sms" | "smsto" | "mailto" => {
                target.split('?').next().filter(|recipient| !recipient.is_empty()).map(decode)
            }
            _ => None,
        };
        readable(&shown.unwrap_or_else(|| decode(target)))
    }
}

struct Intent {
    fallback: Option<Url>,
    package: Option<String>,
}

/// Reads an `intent:` link the way Android's `Intent.parseUri` does, and returns
/// `None` if it is malformed or could reach more than a link should: a component
/// or selector can start screens that were never meant to be opened from the web,
/// and a `content:` or `file:` address can make another app leak its files.
fn check_intent(url: &Url) -> Option<Intent> {
    let text = url.as_str();
    // Android reads anything after the last `#` that is not `Intent;` as an older
    // format, which can name a component too.
    let (data, parameters) = text.split_at_checked(text.rfind('#')?)?;
    let data = data.strip_prefix("intent:")?;
    let parameters = parameters.strip_prefix(INTENT_MARKER)?;
    let parameters = parameters.strip_suffix(';').unwrap_or(parameters);
    let parameters = match parameters.strip_suffix("end")? {
        "" => "",
        parameters => parameters.strip_suffix(';')?,
    };

    let mut intent = Intent { fallback: None, package: None };
    let mut has_scheme = false;
    for parameter in parameters.split(';') {
        let (key, value) = parameter.split_once('=').unwrap_or((parameter, ""));
        let value = decode(value);
        match key.trim().to_ascii_lowercase().as_str() {
            "component" | "sel" => return None,
            "scheme" => {
                has_scheme = true;
                if !is_allowed_target(&value) {
                    return None;
                }
            }
            "package" => intent.package = Some(value).filter(|package| !package.is_empty()),
            "s.browser_fallback_url" => {
                intent.fallback =
                    Url::parse(&value).ok().filter(|url| matches!(url.scheme(), "http" | "https"));
            }
            _ => {}
        }
    }
    // Without a `scheme` parameter, the data itself is the inner address.
    if !has_scheme && let Some((scheme, _)) = data.split_once(':') {
        let is_scheme = !scheme.contains(['/', '?']);
        if is_scheme && !is_allowed_target(scheme) {
            return None;
        }
    }
    Some(intent)
}

/// Whether an intent may carry an address with this scheme.
fn is_allowed_target(scheme: &str) -> bool {
    let scheme = scheme.to_ascii_lowercase();
    let well_formed = scheme.starts_with(|c: char| c.is_ascii_alphabetic())
        && scheme.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
    let dangerous = matches!(
        scheme.as_str(),
        // The second line wraps another intent or addresses app-internal data, and the rest
        // belongs to browser engines.
        "file"
            | "content"
            | "javascript"
            | "data"
            | "blob"
            | "about"
            | "intent"
            | "android-app"
            | "android.resource"
            | "chrome"
            | "resource"
            | "view-source"
            | "jar"
            | "moz-extension"
            | "moz-icon"
    );
    well_formed && !dangerous
}

fn decode(text: &str) -> String {
    percent_decode_str(text).decode_utf8_lossy().into_owned()
}

/// Removes what cannot be seen or changes how the rest reads, and shortens the text.
fn readable(text: &str) -> String {
    let mut characters = text.chars().filter(|c| !c.is_control() && !is_invisible(*c));
    let mut shown: String = characters.by_ref().take(MAX_DISPLAY_CHARS).collect();
    if characters.next().is_some() {
        shown.push('…');
    }
    shown
}

/// Zero-width characters, line separators and the bidirectional controls.
fn is_invisible(character: char) -> bool {
    matches!(
        character,
        '\u{ad}'
            | '\u{61c}'
            | '\u{180e}'
            | '\u{200b}'..='\u{200f}'
            | '\u{2028}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}'
            | '\u{feff}'
            | '\u{fff9}'..='\u{fffb}'
            | '\u{e0000}'..='\u{e007f}'
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn navigation(url: &str) -> Navigation {
        classify(&Url::parse(url).unwrap())
    }

    fn link(url: &str) -> ExternalLink {
        match navigation(url) {
            Navigation::External(link) => link,
            other => panic!("{url} is {other:?}"),
        }
    }

    #[test]
    fn addresses_are_sorted_by_scheme() {
        for url in ["https://a.example/", "HTTP://a.example", "about:blank", "data:,x", "blob:x"] {
            assert_eq!(navigation(url), Navigation::Web, "{url}");
        }
        for url in [
            "tel:1",
            "sms:1",
            "smsto:1",
            "mailto:a@b.c",
            "geo:1,2",
            "market://details?id=x",
            "upi://pay?pa=a@b",
            "whatsapp://send?text=x",
        ] {
            assert_eq!(link(url).scheme, url.split(':').next().unwrap());
        }
        for url in [
            "file:///data/data/x",
            "content://contacts/1",
            "chrome://settings",
            "resource://x",
            "moz-extension://x/y",
            "view-source:https://a.example",
            "android.resource://com.example/1",
            "android-app://com.example",
        ] {
            assert_eq!(navigation(url), Navigation::Refused, "{url}");
        }
    }

    #[test]
    fn overlong_links_are_refused() {
        assert!(matches!(
            navigation(&format!("tel:{}", "1".repeat(MAX_LINK_BYTES - 4))),
            Navigation::External(_)
        ));
        let too_long = "1".repeat(MAX_LINK_BYTES - 3);
        assert_eq!(navigation(&format!("tel:{too_long}")), Navigation::Refused);
        // Web addresses have their own, much larger limits.
        assert_eq!(navigation(&format!("https://a.example/{too_long}")), Navigation::Web);
    }

    #[test]
    fn intents_offer_their_web_fallback() {
        let scan = "intent://scan/#Intent;scheme=zxing;package=com.example.scan;";
        let with = |fallback: &str| {
            link(&format!("{scan}S.browser_fallback_url={fallback};end")).fallback.map(String::from)
        };
        assert_eq!(
            with("https%3A%2F%2Fa.example%2F%3Fq%3D1%3B2").as_deref(),
            Some("https://a.example/?q=1;2")
        );
        for unusable in ["javascript%3Aalert(1)", "file%3A%2F%2F%2Fx", "intent%3Ax", "", "%FF"] {
            assert_eq!(with(unusable), None, "{unusable}");
        }
        assert_eq!(link(&format!("{scan}end")).fallback, None);
        assert_eq!(link(&format!("{scan}end;")).display(), "com.example.scan");
        assert_eq!(link("intent://a.example/x#Intent;end").display(), "a.example/x#Intent;end");
        link("intent:https://a.example/#top#Intent;package=com.example;end");
    }

    #[test]
    fn intents_that_reach_too_far_are_refused() {
        for url in [
            "intent://x#Intent;component=com.example/.Private;end",
            "intent://x#Intent;scheme=https;COMPONENT=com.example/.Private;end",
            "intent://x#Intent;SEL;action=a;end",
            "intent://x#Intent;scheme=file;end",
            "intent://x#Intent;scheme=Content;end",
            "intent://x#Intent;scheme=%63ontent;end",
            "intent://x#Intent;scheme=content%3A%2F%2Fx;end",
            "intent://x#Intent;scheme=javascript;scheme=https;end",
            "intent://x#Intent;scheme=data;end",
            "intent://x#Intent;scheme=;end",
            "intent:content://contacts/1#Intent;end",
            "intent:file:///data/x#Intent;package=com.example;end",
            "intent:intent://x#Intent;end",
            // After `end`, or cut off before it.
            "intent://x#Intent;end;component=com.example/.Private",
            "intent://x#Intent;package=com.example",
            "intent://x#Intent;weekend",
            // The format Android used before, and none at all.
            "intent://x#action(a)component(com.example!Private)",
            "intent://x#Intent;end#component(com.example!Private)",
            "intent://x",
        ] {
            assert_eq!(navigation(url), Navigation::Refused, "{url}");
        }
    }

    #[test]
    fn the_confirmation_shows_what_is_really_there() {
        for (url, expected) in [
            ("tel:+1%20555%200100", "+1 555 0100"),
            ("tel:*%2306%23", "*#06#"),
            ("tel://5550100", "5550100"),
            ("sms:5550100?body=hello", "5550100"),
            ("mailto:a%40b.example?subject=x", "a@b.example"),
            ("mailto:?to=a@b.example", "?to=a@b.example"),
            ("geo:0,0?q=Main%20Street", "0,0?q=Main Street"),
            ("market://details?id=com.example", "details?id=com.example"),
            ("tel:555%E2%80%AE0010%0A%00%E2%80%8B1", "55500101"),
            ("intent://x#Intent;package=com.%E2%80%AEexample;end", "com.example"),
        ] {
            assert_eq!(link(url).display(), expected, "{url}");
        }
        let long = link(&format!("tel:{}", "1".repeat(1000))).display();
        assert_eq!(long.chars().count(), MAX_DISPLAY_CHARS + 1);
        assert!(long.ends_with('…'));
    }
}
