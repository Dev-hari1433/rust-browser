# servo-constellation 0.9.0, patched

A copy of [servo-constellation 0.9.0](https://crates.io/crates/servo-constellation/0.9.0) under the
Mozilla Public License 2.0, without its integration tests. `[patch.crates-io]` in the
workspace's `Cargo.toml` puts it in place of the original.

Only `constellation.rs` differs. The original can keep a tab private, but nothing can ask for
it. Here, a new tab whose first address starts with `browser-private:` is private, and stays
so after a crash. Only the browser can create tabs this way, not a page.

It also ignores an address that the embedder asks for while another page is on its way, so a
server that does not answer would block the tab. Here, the new address replaces the old one.

And `window.stop()` stops the page that is on its way, not only the one that is shown.
