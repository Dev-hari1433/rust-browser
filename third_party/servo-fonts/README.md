# servo-fonts 0.9.0, patched

A copy of [servo-fonts 0.9.0](https://crates.io/crates/servo-fonts/0.9.0) under the
Mozilla Public License 2.0, without its tests. `[patch.crates-io]` in the workspace's
`Cargo.toml` puts it in place of the original.

Only `platform/freetype/android/font_list.rs` differs. The original skips every family
in Android's `fonts.xml` that has no name. Those are the fallback fonts, so Hindi,
Telugu, Arabic, Chinese, emoji and most other scripts were drawn as empty boxes. This
version keeps such families under their language tag and looks there first. It also reads
the face index, which the Chinese, Japanese and Korean fonts need. Like Android itself, it
skips families marked `ignore` and fonts that the device does not have, and it uses all
families for one language, such as the separate one for flags.

Drop this directory once a Servo release does the same.
