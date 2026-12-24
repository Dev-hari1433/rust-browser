//! The page around the article: our own head, style sheet and header.

use crate::ReaderTheme;
use crate::article::Article;
use crate::sanitize::escape;

/// Images are the only thing a reader page may load, and nothing in it may run.
const POLICY: &str = "default-src 'none'; img-src http: https: data:; style-src 'unsafe-inline'";

struct Palette {
    scheme: &'static str,
    background: &'static str,
    text: &'static str,
    /// The header line and captions.
    muted: &'static str,
    link: &'static str,
    /// Behind code and table headings.
    surface: &'static str,
    border: &'static str,
}

const LIGHT: Palette = Palette {
    scheme: "light",
    background: "#fafafa",
    text: "#1a1a1a",
    muted: "#5a5a5a",
    link: "#0b57d0",
    surface: "#eeeeee",
    border: "#c8c8c8",
};

const DARK: Palette = Palette {
    scheme: "dark",
    background: "#1c1b1f",
    text: "#e6e1e5",
    muted: "#b0aab4",
    link: "#a8c7fa",
    surface: "#2b2930",
    border: "#4f4b55",
};

const AMOLED: Palette = Palette {
    scheme: "dark",
    background: "#000000",
    text: "#e0e0e0",
    muted: "#a8a8a8",
    link: "#a8c7fa",
    surface: "#161616",
    border: "#3c3c3c",
};

/// Tables scroll sideways by themselves (`display: block`), as code does, so that the
/// page never does. Side margins and borders follow the direction of the text.
const LAYOUT: &str = "\
html{font-size:18px;-webkit-text-size-adjust:100%}\
body{margin:0;font-family:Georgia,'Noto Serif','Droid Serif',serif;line-height:1.6;\
overflow-wrap:break-word}\
main{display:block;box-sizing:border-box;max-width:40em;margin:0 auto;padding:1.5em 1.1em 4em}\
header{margin:0 0 1.6em;padding:0 0 1em;border-bottom:1px solid}\
h1,h2,h3,h4,h5,h6,.about{font-family:Roboto,'Noto Sans',system-ui,sans-serif}\
h1,h2,h3,h4,h5,h6{line-height:1.3;margin:1.6em 0 .5em}\
h1{font-size:1.65em;margin:0 0 .5em}\
h2{font-size:1.35em}h3{font-size:1.15em}h4,h5,h6{font-size:1em}\
.about{font-size:.8em;margin:.2em 0}\
p,ul,ol,dl,pre,table,blockquote,figure{margin:0 0 1.1em}\
ul,ol{padding-inline-start:1.5em}li{margin:0 0 .35em}\
dd{margin:0 0 .5em;margin-inline-start:1.5em}\
img{max-width:100%;height:auto}\
figure img{display:block;margin:0 auto}\
figcaption,caption,small{font-size:.8em;line-height:1.45}\
figcaption{margin-top:.5em}\
blockquote{padding-inline-start:1em;border-inline-start:3px solid}\
pre,code,kbd,samp{font-family:'Roboto Mono','Noto Sans Mono',monospace;font-size:.85em}\
pre{overflow-x:auto;padding:.8em 1em;line-height:1.45;border-radius:6px;white-space:pre;\
direction:ltr;text-align:left}\
pre code{font-size:1em;padding:0}\
code{padding:.1em .3em;border-radius:4px}\
table{display:block;max-width:100%;overflow-x:auto;border-collapse:collapse;font-size:.9em}\
th,td{border:1px solid;padding:.4em .7em;text-align:start;vertical-align:top}\
hr{border:0;border-top:1px solid;margin:2em 0}\
sup,sub{line-height:1}";

pub(crate) fn page(article: &Article, theme: ReaderTheme) -> String {
    let title = escape(&article.title);
    let mut attributes = String::new();
    if let Some(lang) = &article.lang {
        attributes.push_str(&format!(" lang=\"{}\"", escape(lang)));
    }
    if let Some(direction) = article.direction {
        attributes.push_str(&format!(" dir=\"{direction}\""));
    }
    let byline = match &article.byline {
        Some(byline) => format!("<p class=\"about\" dir=\"auto\">{}</p>", escape(byline)),
        None => String::new(),
    };
    format!(
        "<!DOCTYPE html>\n<html{attributes}><head><meta charset=\"utf-8\">\
         <meta http-equiv=\"Content-Security-Policy\" content=\"{POLICY}\">\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
         <title>{title}</title><style>{LAYOUT}{colors}</style></head>\n\
         <body><main><header><p class=\"about\" dir=\"auto\">{site}</p><h1 dir=\"auto\">{title}</h1>\
         {byline}<p class=\"about\" lang=\"en\" dir=\"ltr\">{minutes} min read</p></header>\n\
         {body}\n</main></body></html>\n",
        colors = colors(theme),
        site = escape(&article.site),
        minutes = article.words.minutes(),
        body = article.body,
    )
}

fn colors(theme: ReaderTheme) -> String {
    match theme {
        ReaderTheme::Light => rules(&LIGHT),
        ReaderTheme::Dark => rules(&DARK),
        ReaderTheme::Amoled => rules(&AMOLED),
        ReaderTheme::System => {
            format!("{}@media (prefers-color-scheme:dark){{{}}}", rules(&LIGHT), rules(&DARK))
        }
    }
}

fn rules(palette: &Palette) -> String {
    let Palette { scheme, background, text, muted, link, surface, border } = palette;
    format!(
        "html{{color-scheme:{scheme}}}\
         html,body{{background:{background};color:{text}}}\
         a{{color:{link}}}\
         .about,figcaption,caption{{color:{muted}}}\
         pre,code,th{{background:{surface}}}\
         header,blockquote,th,td,hr{{border-color:{border}}}"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Relative luminance as WCAG 2 defines it.
    fn luminance(color: &str) -> f64 {
        let channel = |at: usize| {
            let value = f64::from(u8::from_str_radix(&color[at..at + 2], 16).unwrap()) / 255.0;
            if value <= 0.04045 { value / 12.92 } else { ((value + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * channel(1) + 0.7152 * channel(3) + 0.0722 * channel(5)
    }

    fn contrast(a: &str, b: &str) -> f64 {
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn text_is_readable_in_every_palette() {
        assert!((contrast("#000000", "#ffffff") - 21.0).abs() < 0.01);
        for palette in [LIGHT, DARK, AMOLED] {
            for color in [palette.text, palette.muted, palette.link] {
                for background in [palette.background, palette.surface] {
                    let ratio = contrast(color, background);
                    assert!(ratio >= 4.5, "{color} on {background}: {ratio:.2}");
                }
            }
        }
    }

    #[test]
    fn amoled_is_really_black() {
        assert!(colors(ReaderTheme::Amoled).contains("html,body{background:#000000;"));
    }

    #[test]
    fn only_the_system_theme_asks_the_system() {
        for theme in [ReaderTheme::Light, ReaderTheme::Dark, ReaderTheme::Amoled] {
            assert!(!colors(theme).contains("prefers-color-scheme"));
        }
        let system = colors(ReaderTheme::System);
        let (light, dark) = system.split_once("@media (prefers-color-scheme:dark)").unwrap();
        assert!(light.contains(LIGHT.background) && dark.contains(DARK.background));
    }
}
