//! What filter lists refer to by name: functions that run in a page before its own scripts
//! (`##+js(…)`), and harmless files that take the place of blocked ones (`$redirect=`).
//!
//! Without them, most rules against windows that open by themselves, against ads inside of
//! videos and against walls for people with a blocker do nothing.

use adblock::resources::{MimeType, PermissionMask, Resource, ResourceType};
use base64::Engine as _;
use base64::prelude::BASE64_STANDARD;

/// What lists of uBlock Origin may use and others may not: it can store anything in the name
/// of a site or press its buttons.
pub(crate) const TRUSTED: PermissionMask = PermissionMask::from_bits(1);

const FUNCTIONS: &str = include_str!("../scriptlets/scriptlets.js");

/// The smallest picture there is, and one that is transparent as well.
const GIF: &[u8] = b"GIF89a\x01\0\x01\0\x80\0\0\0\0\0\0\0\0!\xf9\x04\x01\0\0\0\0,\0\0\0\0\x01\0\x01\0\0\x02\x02D\x01\0;";

/// Names as the lists write them, the kind of file, and what is in it.
const FILES: [(&[&str], MimeType, &[u8]); 16] = [
    (&["noop.js", "noopjs", "blank-js"], MimeType::ApplicationJavascript, b"(function(){})();"),
    (&["noop.txt", "nooptext", "blank-text"], MimeType::TextPlain, b""),
    (&["noop.css", "noopcss", "blank-css"], MimeType::TextCss, b""),
    (&["noop.json", "noopjson"], MimeType::ApplicationJson, b"{}"),
    (
        &["noop.html", "noopframe"],
        MimeType::TextHtml,
        b"<!DOCTYPE html><html><head></head><body></body></html>",
    ),
    (
        &["1x1.gif", "1x1-transparent.gif", "2x2.png", "3x2.png", "32x32.png"],
        MimeType::ImageGif,
        GIF,
    ),
    (
        &["noop-0.1s.mp3", "noopmp3-0.1s", "abp-resource:blank-mp3", "noop-0.5s.mp3"],
        MimeType::AudioMp3,
        include_bytes!("../scriptlets/stand-ins/noop-0.1s.mp3"),
    ),
    (
        &["noop-1s.mp4", "noopmp4-1s", "blank-mp4"],
        MimeType::VideoMp4,
        include_bytes!("../scriptlets/stand-ins/noop-1s.mp4"),
    ),
    (
        &["noop-vmap1.0.xml", "noop-vmap1.xml", "noopvmap-1.0"],
        MimeType::TextXml,
        br#"<vmap:VMAP xmlns:vmap="http://www.iab.net/videosuite/vmap" version="1.0"></vmap:VMAP>"#,
    ),
    (
        &[
            "noop-vast3.xml",
            "noopvast-3.0",
            "noop-vast2.xml",
            "noopvast-2.0",
            "noop-vast4.xml",
            "noopvast-4.0",
        ],
        MimeType::TextXml,
        br#"<VAST version="3.0"></VAST>"#,
    ),
    (
        &["google-ima.js"],
        MimeType::ApplicationJavascript,
        include_bytes!("../scriptlets/stand-ins/google-ima.js"),
    ),
    (
        &["googletagservices_gpt.js", "googletagservices.com/gpt.js", "googletagservices-gpt"],
        MimeType::ApplicationJavascript,
        include_bytes!("../scriptlets/stand-ins/googletagservices_gpt.js"),
    ),
    (
        &[
            "googlesyndication_adsbygoogle.js",
            "googlesyndication.com/adsbygoogle.js",
            "googlesyndication-adsbygoogle",
        ],
        MimeType::ApplicationJavascript,
        include_bytes!("../scriptlets/stand-ins/googlesyndication_adsbygoogle.js"),
    ),
    (
        &["google-analytics_analytics.js", "google-analytics.com/analytics.js", "google-analytics"],
        MimeType::ApplicationJavascript,
        include_bytes!("../scriptlets/stand-ins/google-analytics_analytics.js"),
    ),
    (
        &[
            "googletagmanager_gtm.js",
            "googletagmanager.com/gtm.js",
            "google-analytics_ga.js",
            "googletagmanager-gtm",
        ],
        MimeType::ApplicationJavascript,
        include_bytes!("../scriptlets/stand-ins/googletagmanager_gtm.js"),
    ),
    (
        &["prebid-ads.js"],
        MimeType::ApplicationJavascript,
        include_bytes!("../scriptlets/stand-ins/prebid-ads.js"),
    ),
];

/// Everything that an engine can be asked for.
pub(crate) fn resources() -> Vec<Resource> {
    let files = FILES.iter().filter_map(|(names, kind, content)| {
        let mut names = names.iter().map(|name| (*name).to_owned());
        Some(Resource {
            name: names.next()?,
            aliases: names.collect(),
            kind: ResourceType::Mime(kind.clone()),
            content: BASE64_STANDARD.encode(content),
            dependencies: Vec::new(),
            permission: PermissionMask::default(),
        })
    });
    functions().into_iter().chain(files).collect()
}

/// Takes the file apart: each part starts with `/// ` and the names of a function.
fn functions() -> Vec<Resource> {
    let parts: Vec<_> = FUNCTIONS
        .split("\n/// ")
        .skip(1)
        .filter_map(|part| part.split_once('\n'))
        .filter_map(|(names, code)| Some((names, name_of(code)?, code.trim())))
        .collect();
    let shared: Vec<&str> =
        parts.iter().filter(|(names, ..)| *names == "shared").map(|(_, name, _)| *name).collect();
    parts
        .iter()
        .filter_map(|(names, own, code)| {
            let mut names = names.split(' ');
            let is_trusted = names.clone().next() == Some("trusted");
            let is_shared = names.clone().next() == Some("shared");
            if is_trusted {
                names.next();
            }
            let mut names = names.map(|name| format!("{name}.js"));
            let name = if is_shared { file_name(own) } else { names.next()? };
            let dependencies = shared
                .iter()
                .filter(|other| *other != own && code.contains(&format!("{other}(")))
                .map(|other| file_name(other))
                .collect();
            Some(Resource {
                name,
                aliases: if is_shared { Vec::new() } else { names.collect() },
                kind: ResourceType::Mime(if is_shared {
                    MimeType::FnJavascript
                } else {
                    MimeType::ApplicationJavascript
                }),
                content: BASE64_STANDARD.encode(code),
                dependencies,
                permission: if is_trusted { TRUSTED } else { PermissionMask::default() },
            })
        })
        .collect()
}

fn name_of(code: &str) -> Option<&str> {
    code.strip_prefix("function ")?.split('(').next()
}

fn file_name(function: &str) -> String {
    format!("{function}.fn")
}

#[cfg(test)]
#[expect(clippy::unwrap_used)]
mod tests {
    use adblock::resources::InMemoryResourceStorage;

    use super::*;

    #[test]
    fn every_part_can_be_used() {
        let mut storage = InMemoryResourceStorage::default();
        let all = resources();
        for resource in all.clone() {
            let name = resource.name.clone();
            storage.add_resource(resource).unwrap_or_else(|error| panic!("{name}: {error}"));
        }
        let starts = FUNCTIONS.lines().filter(|line| line.starts_with("/// ")).count();
        assert_eq!(all.len(), starts + FILES.len(), "each part starts with a function");
        let find = |name: &str| all.iter().find(|it| it.name == name).unwrap();
        assert!(find("trusted-set-cookie.js").permission.to_bits() == 1);
        assert!(find("set-constant.js").aliases.contains(&"set.js".to_owned()));
        assert_eq!(find("set-constant.js").dependencies.len(), 2, "constant and fix");
    }
}
