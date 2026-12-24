//! Small documents the browser itself puts in place of a page.

use url::Url;

fn escape(text: &str) -> String {
    text.chars().fold(String::with_capacity(text.len()), |mut escaped, character| {
        match character {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&#39;"),
            other => escaped.push(other),
        }
        escaped
    })
}

/// Shown when the request policy refuses to load a page.
pub(crate) fn blocked(url: &Url, reason: &str) -> String {
    format!(
        "<!doctype html><meta charset=utf-8>\
         <meta name=viewport content=\"width=device-width\"><title>Page blocked</title>\
         <style>body{{font:16px/1.5 sans-serif;margin:3rem 1.5rem;color:#222;background:#fff}}\
         p{{overflow-wrap:anywhere}}</style>\
         <h1>Page blocked</h1><p>{}</p><p>Reason: {}.</p>",
        escape(url.as_str()),
        escape(reason),
    )
}

/// Moves an insecure page load to `url` without leaving a history entry.
///
/// Servo does not follow a redirect status on an intercepted response, so the
/// upgrade has to happen from inside a document.
pub(crate) fn redirect(url: &Url) -> String {
    // `<` would allow `</script>` to end the block early.
    let script = serde_json::Value::from(url.as_str()).to_string().replace('<', "\\u003c");
    let attribute = escape(url.as_str());
    format!(
        "<!doctype html><meta charset=utf-8><title></title><script>location.replace({script})\
         </script><noscript><meta http-equiv=refresh content=\"0;url={attribute}\"></noscript>"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markup_in_urls_and_reasons_is_inert() {
        let url = Url::parse("https://example.com/?a='\"</script>#<b>").unwrap();
        let page = blocked(&url, "<script>alert(1)</script>");
        assert!(!page.contains("<script>") && !page.contains("<b>"));
        let page = redirect(&url);
        assert_eq!(page.matches("</script>").count(), 1);
        assert_eq!(page.matches("content=\"").count(), 1);
    }
}
