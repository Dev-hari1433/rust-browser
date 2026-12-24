# servo-net 0.9.0, patched

A copy of [servo-net 0.9.0](https://crates.io/crates/servo-net/0.9.0) under the
Mozilla Public License 2.0, without its integration tests. `[patch.crates-io]` in the
workspace's `Cargo.toml` puts it in place of the original.

What differs, so that it can be carried over to the next Servo release:

- `browser_hooks.rs` is new. It reports files that a server sent instead of a page, reports
  failed page loads, sets the user agent of single tabs, reads cookies for downloads, and
  clears what private tabs left in memory. Servo's embedding API has none of these.
- `fetch/methods.rs` calls the hook after a page load. The "continue anyway" button of the
  certificate warning accepts the certificate for the host of that page only, not for every host.
- `connector.rs` stores those exceptions by host and describes certificate errors in words.
- `http_loader.rs` uses these words and the user agent of the tab.
- `resource_thread.rs` gives private tabs a TLS configuration that never resumes sessions,
  which would link one private session to the next.
- `websocket_loader.rs` connects through the proxy. The original connects, and looks names up,
  by itself, which would bypass DNS over HTTPS and the protection of the local network.
