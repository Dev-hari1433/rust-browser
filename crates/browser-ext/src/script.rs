//! User scripts: reading their header, and preparing them for a page.

use thiserror::Error;
use url::Url;

use crate::pattern::{MatchPattern, PatternError};

const START: &str = "==UserScript==";
const END: &str = "==/UserScript==";
pub const MAX_SOURCE: usize = 1024 * 1024;

/// What scripts may ask for in `@grant`. Everything else needs parts of a real
/// extension system, and a script that misses them would fail halfway.
const GRANTS: &[&str] =
    &["none", "unsafeWindow", "GM_info", "GM.info", "GM_addStyle", "GM.addStyle", "GM_log"];

#[derive(Clone, Debug, Eq, Error, PartialEq)]
pub enum ScriptError {
    #[error("the script has no header; it must start with // ==UserScript==")]
    NoHeader,
    #[error("the header has no @name")]
    NoName,
    #[error("the header has no @match, so the script would never run")]
    NoMatch,
    #[error(transparent)]
    Pattern(#[from] PatternError),
    #[error("@run-at {0} is not supported")]
    RunAt(String),
    #[error("the script needs {0}, which this browser does not have")]
    Unsupported(String),
    #[error("the script is too large")]
    TooLarge,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum RunAt {
    /// Before anything of the page is there.
    Start,
    /// When the document is complete, but not yet its pictures.
    #[default]
    End,
    /// After everything has loaded.
    Idle,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UserScript {
    pub name: String,
    pub version: String,
    pub run_at: RunAt,
    matches: Vec<MatchPattern>,
    excludes: Vec<MatchPattern>,
    source: String,
}

impl UserScript {
    pub fn parse(source: &str) -> Result<Self, ScriptError> {
        if source.len() > MAX_SOURCE {
            return Err(ScriptError::TooLarge);
        }
        let (mut name, mut version) = (String::new(), String::new());
        let mut run_at = RunAt::default();
        let (mut matches, mut excludes) = (Vec::new(), Vec::new());
        for (key, value) in header(source)? {
            match key {
                "name" => name = value.chars().filter(|c| !c.is_control()).take(100).collect(),
                "version" => version = value.chars().take(40).collect(),
                "match" | "include" => matches.push(value.parse()?),
                "exclude" | "exclude-match" => excludes.push(value.parse()?),
                "run-at" => {
                    run_at = match value {
                        "document-start" => RunAt::Start,
                        "document-end" | "document-body" => RunAt::End,
                        "document-idle" => RunAt::Idle,
                        other => return Err(ScriptError::RunAt(other.to_owned())),
                    }
                }
                "grant" if !GRANTS.contains(&value) => {
                    return Err(ScriptError::Unsupported(value.to_owned()));
                }
                "require" | "resource" => {
                    return Err(ScriptError::Unsupported(format!("@{key} {value}")));
                }
                _ => {}
            }
        }
        if name.is_empty() {
            return Err(ScriptError::NoName);
        }
        if matches.is_empty() {
            return Err(ScriptError::NoMatch);
        }
        Ok(Self { name, version, run_at, matches, excludes, source: source.to_owned() })
    }

    pub fn applies_to(&self, url: &Url) -> bool {
        let any = |patterns: &[MatchPattern]| patterns.iter().any(|pattern| pattern.matches(url));
        any(&self.matches) && !any(&self.excludes)
    }

    /// The script as the engine should run it: at the right time, only in the page
    /// itself and not in its frames, and with its failures on the console.
    pub fn to_javascript(&self) -> String {
        let info = serde_json::json!({
            "script": { "name": self.name, "version": self.version },
            "scriptHandler": "browser-ext",
        });
        let name = serde_json::Value::from(self.name.as_str());
        let when = match self.run_at {
            RunAt::Start => "run();",
            RunAt::End => {
                "if (document.readyState === 'loading') \
                 document.addEventListener('DOMContentLoaded', run, { once: true }); else run();"
            }
            RunAt::Idle => {
                "if (document.readyState === 'complete') setTimeout(run); \
                 else addEventListener('load', () => setTimeout(run), { once: true });"
            }
        };
        format!(
            "(() => {{\n\
             if (window !== window.top) return;\n\
             const unsafeWindow = window.wrappedJSObject || window, GM_info = {info}, GM_log = console.log.bind(console);\n\
             const GM_addStyle = css => {{\n\
             const style = document.createElement('style');\n\
             style.textContent = css;\n\
             (document.head || document.documentElement).append(style);\n\
             return style;\n\
             }};\n\
             const GM = {{ info: GM_info, addStyle: async css => GM_addStyle(css) }};\n\
             const script = function () {{\n{source}\n}};\n\
             const run = () => {{\n\
             try {{ script.call(window); }}\n\
             catch (error) {{ console.error('User script', {name}, 'failed:', String(error)); }}\n\
             }};\n\
             {when}\n\
             }})();",
            source = self.source,
        )
    }
}

fn comment(line: &str) -> Option<&str> {
    line.trim().strip_prefix("//").map(str::trim)
}

/// The lines `// @key value` of the header.
fn header(source: &str) -> Result<Vec<(&str, &str)>, ScriptError> {
    let mut lines = source.lines().map(comment).skip_while(|line| *line != Some(START));
    lines.next().ok_or(ScriptError::NoHeader)?;
    let mut entries = Vec::new();
    for line in lines {
        match line {
            Some(END) => return Ok(entries),
            Some(line) => {
                if let Some(entry) = line.strip_prefix('@') {
                    let (key, value) = entry.split_once(char::is_whitespace).unwrap_or((entry, ""));
                    entries.push((key, value.trim()));
                }
            }
            None => {}
        }
    }
    Err(ScriptError::NoHeader)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn script(header: &str) -> Result<UserScript, ScriptError> {
        UserScript::parse(&format!("// ==UserScript==\n{header}\n// ==/UserScript==\ngo(); // end"))
    }

    #[test]
    fn the_header_is_understood() {
        let script = script(
            "// @name        Hello \n// @name:de Hallo\n//@version 1.2\n// @match https://a.example/*\n\
             // @match *://b.example/*\n// @exclude https://a.example/private/*\n\n\
             // @run-at document-start\n// @grant GM_addStyle\n// @noframes",
        )
        .unwrap();
        assert_eq!((script.name.as_str(), script.version.as_str()), ("Hello", "1.2"));
        assert_eq!(script.run_at, RunAt::Start);
        let applies = |url: &str| script.applies_to(&Url::parse(url).unwrap());
        assert!(applies("https://a.example/") && applies("http://b.example/x"));
        assert!(!applies("https://a.example/private/x") && !applies("https://c.example/"));
    }

    #[test]
    fn unusable_scripts_say_why() {
        let named = "// @name x\n// @match *://*/*\n";
        assert_eq!(UserScript::parse("alert(1)"), Err(ScriptError::NoHeader));
        assert_eq!(UserScript::parse("// ==UserScript==\n// @name x"), Err(ScriptError::NoHeader));
        assert_eq!(script("// @match *://*/*"), Err(ScriptError::NoName));
        assert_eq!(script("// @name x"), Err(ScriptError::NoMatch));
        assert!(matches!(script("// @name x\n// @match a"), Err(ScriptError::Pattern(_))));
        for (line, what) in [
            ("// @grant GM_xmlhttpRequest", "GM_xmlhttpRequest"),
            ("// @require https://a.example/x.js", "@require https://a.example/x.js"),
        ] {
            let error = script(&format!("{named}{line}"));
            assert_eq!(error, Err(ScriptError::Unsupported(what.into())));
        }
        assert!(matches!(
            script(&format!("{named}// @run-at context-menu")),
            Err(ScriptError::RunAt(_))
        ));
        assert_eq!(UserScript::parse(&"x".repeat(MAX_SOURCE + 1)), Err(ScriptError::TooLarge));
    }

    #[test]
    fn scripts_are_wrapped_for_the_page() {
        let named = "// @name It's \"x\"\n// @match *://*/*\n";
        let end = script(named).unwrap().to_javascript();
        assert!(end.contains("go(); // end\n}"), "a comment at the end hides nothing: {end}");
        assert!(end.contains(r#""It's \"x\"""#));
        assert!(end.contains("DOMContentLoaded"));
        let start = script(&format!("{named}// @run-at document-start")).unwrap().to_javascript();
        assert!(start.ends_with("run();\n})();"));
        let idle = script(&format!("{named}// @run-at document-idle")).unwrap().to_javascript();
        assert!(idle.contains("'load'"));
        // Checked by a real JavaScript engine in the tests of `browser-engine`.
    }
}
