# wr_glyph_rasterizer 0.70.1, patched

A copy of [wr_glyph_rasterizer 0.70.1](https://crates.io/crates/wr_glyph_rasterizer/0.70.1), a
part of WebRender, under the Mozilla Public License 2.0, without its examples.
`[patch.crates-io]` in the workspace's `Cargo.toml` puts it in place of the original.

The original draws color glyphs only if they are bitmaps. The emoji font of Android 13 and
later describes them as shapes instead (the `COLR` table), and stayed invisible. This version
draws these with `skrifa` and `tiny-skia`, which Servo already contains:

- `src/color_glyph.rs` is new.
- `src/platform/unix/font.rs` asks it first (`rasterize_color_shapes`), if a font has such a
  table and no bitmaps.

A glyph that uses the color of the text gets black instead, as glyphs are kept without regard
to that color. `crates/browser-engine/tests/colors.html` has a small font to test this with.

Drop this directory once a WebRender release does the same.
