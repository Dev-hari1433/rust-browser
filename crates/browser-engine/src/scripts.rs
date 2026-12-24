//! Calls to the scripts that work inside a page. They run with the rights of the page,
//! which can also see and change their results, so those are never trusted.

use serde_json::json;

/// JSON is almost JavaScript; `<` cannot matter here as nothing is parsed as HTML.
fn call(function: &str, arguments: &[serde_json::Value]) -> String {
    let arguments: Vec<_> = arguments.iter().map(ToString::to_string).collect();
    format!("({})({})", without_comments(function), arguments.join(","))
}

/// The leading comment would otherwise end up inside the parentheses, which is fine,
/// but it would also be sent to the page's process on every call.
fn without_comments(script: &str) -> &str {
    let code = script.lines().take_while(|line| line.starts_with("//"));
    script[code.map(|line| line.len() + 1).sum::<usize>()..].trim_end()
}

pub(crate) const PRIVACY_CONTROL: &str = "Object.defineProperty(Navigator.prototype, \
     'globalPrivacyControl', { get: () => true, configurable: true, enumerable: true });";

/// Servo opens a drop-down on `mousedown` and closes it again when the element then gets
/// the focus. This gives it the focus first.
pub(crate) const FOCUS_BEFORE_OPENING: &str = "addEventListener('mousedown', event => { \
     const element = event.composedPath()[0]; \
     const select = element instanceof Element && element.closest('select'); \
     if (event.isTrusted && select) select.focus({ preventScroll: true }); }, true);";

/// `null` if there is too much of it to process.
pub(crate) const PAGE_SOURCE: &str =
    "(html => html.length > 8e6 ? null : html)(document.documentElement.outerHTML)";

pub(crate) fn find(query: &str, step: i32) -> String {
    call(include_str!("scripts/find.js"), &[json!(query), json!(step)])
}

/// Moves on in the search that is under way, if any.
pub(crate) fn find_next(forward: bool) -> String {
    let query = "(document[Symbol.for('browser.find')] || {}).query";
    let step = if forward { 1 } else { -1 };
    format!("({})({query}, {step})", without_comments(include_str!("scripts/find.js")))
}

pub(crate) fn names() -> &'static str {
    without_comments(include_str!("scripts/names.js"))
}

pub(crate) fn hide(selectors: &[String]) -> String {
    call(include_str!("scripts/hide.js"), &[json!(selectors)])
}

pub(crate) fn at_top(x: f32, y: f32) -> String {
    call(include_str!("scripts/at_top.js"), &[json!(x), json!(y)])
}

/// Makes scripts see the same user agent as the server.
pub(crate) fn user_agent(user_agent: &str) -> String {
    format!(
        "for (const [name, value] of Object.entries({{ userAgent: {agent}, \
         appVersion: {version}, platform: 'Linux x86_64' }})) \
         Object.defineProperty(Navigator.prototype, name, \
         {{ get: () => value, configurable: true, enumerable: true }});",
        agent = json!(user_agent),
        version = json!(user_agent.strip_prefix("Mozilla/").unwrap_or(user_agent)),
    )
}

/// Focuses what is at a point of the surface.
pub(crate) fn focus(x: f32, y: f32) -> String {
    format!(
        "(element => element && (element.closest('a,button,input,select,textarea,[tabindex],\
         [contenteditable]') || element).focus())\
         (document.elementFromPoint({x} / devicePixelRatio, {y} / devicePixelRatio))"
    )
}

/// Replaces the text of the field at a point like a user would.
pub(crate) fn set_text(x: f32, y: f32, text: &str) -> String {
    let (focus, text) = (focus(x, y), json!(text));
    format!(
        "{focus}; ((field, text) => {{ if (!field) return; \
         if ('value' in field) field.value = text; \
         else if (field.isContentEditable) field.textContent = text; \
         field.dispatchEvent(new InputEvent('input', {{ bubbles: true }})); }})\
         (document.activeElement, {text})"
    )
}

pub(crate) fn scroll_page(forward: bool) -> String {
    format!("scrollBy(0, {}innerHeight * 0.8)", if forward { "" } else { "-" })
}

/// "current total" as returned by the find script.
pub(crate) fn parse_find_result(result: &str) -> Option<(u32, u32)> {
    let (current, total) = result.split_once(' ')?;
    Some((current.parse().ok()?, total.parse().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments_cannot_escape_from_their_string() {
        let script = find("\"); alert(1); (\"\u{2028}", 0);
        assert!(script.ends_with("(\"\\\"); alert(1); (\\\"\u{2028}\",0)"), "{script}");
        assert!(script.starts_with("((query, step) =>"));
        assert!(names().starts_with("(() =>") && names().ends_with("()"));
    }

    #[test]
    fn nonsense_from_a_page_is_ignored() {
        assert_eq!(parse_find_result("2 10"), Some((2, 10)));
        for text in ["", "2", "-1 2", "a b", "1 2 3"] {
            assert_eq!(parse_find_result(text), None);
        }
    }
}
