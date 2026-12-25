//! Dark colours for sites that have none of their own.

/// Replaces the colours of a page and leaves pictures alone.
///
/// Backgrounds become transparent, so that the dark one of the page shows through
/// everywhere and nothing hides a picture behind it. What usually floats above the page
/// needs a background of its own to be readable. Inverting the page with a filter would
/// keep more of its design, but redraws everything for each scrolled frame and turns
/// sites that are dark already into bright ones.
pub const DARK_STYLE: &str = "\
:root { color-scheme: dark !important; }
html, body { background-color: #121212 !important; background-image: none !important; }
:not(img, picture, video, canvas, iframe, embed, object, svg, svg *) {
  background-color: transparent;
  color: #e4e4e4 !important;
  border-color: #4a4a4a !important;
  text-shadow: none !important;
  box-shadow: none !important;
}
:not(html, body, img, picture, video, canvas, iframe, embed, object, svg, svg *,
     header, nav, dialog, input, textarea, select, button, pre, code, mark, menu) {
  background-color: transparent !important;
}
header, nav, dialog, menu, pre, code, [role=dialog], [role=menu], [role=listbox],
[role=tooltip], [popover] { background-color: #1e1e1e !important; }
input, textarea, select, button { background-color: #2a2a2a !important; }
mark { background-color: #5c4a00 !important; }
a, a * { color: #8ab4f8 !important; }
a:visited, a:visited * { color: #c9a2f9 !important; }
::placeholder { color: #9a9a9a !important; }
";
