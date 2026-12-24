# servo-storage 0.9.0, patched

A copy of [servo-storage 0.9.0](https://crates.io/crates/servo-storage/0.9.0) under the
Mozilla Public License 2.0, without its integration tests. `[patch.crates-io]` in the
workspace's `Cargo.toml` puts it in place of the original.

What differs:

- `browser_hooks.rs` is new and empties `localStorage` and `sessionStorage` completely, for
  either normal or private tabs. Servo's embedding API clears them by registered domain,
  which leaves out IP addresses, and always for both kinds of tabs at once.
- `storage_thread.rs` keeps everything that private tabs store in memory. The original gives
  them the directory of the normal tabs.
- `client_storage.rs` refuses databases to private tabs instead of writing them to a
  temporary directory.
