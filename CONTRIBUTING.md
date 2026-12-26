# Contributing

Thank you for helping. Bug reports, ideas, fixes and better words are all welcome. Be kind, and
assume that others mean well.

## Report a problem

Use the [issue forms](https://github.com/Dev-hari1433/rust-browser/issues/new/choose). When a page does
not load, "Copy error report" on the error page has what is needed. It names the host, but never the
whole address. Security problems go [this way](SECURITY.md).

## Change something

1. For anything large, open an issue first, so that nobody works in vain.
2. Fork, make a branch, and build it as the [README](README.md#build-from-source) says.
3. Add a test that fails without your change.
4. Run the checks below, and open a pull request that says what changes for the user.

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
node --test android/extension-tests/*.mjs
cd android && ./gradlew :app:testDebugUnitTest :app:lintRelease
```

GitHub runs these too, builds the release APK and uses it on an emulator.

## What must stay true

- `browser-core`, `browser-net` and `browser-storage` know nothing of Android or Gecko.
- `browser-ffi` does not panic: no `unwrap`, `expect`, `panic!` or unchecked index.
- Nothing blocks Android's main thread.
- A test is never made weaker to turn a run green. What cannot be proven is reported as not proven.
- No keys, passwords or personal data in the repository.

[ARCHITECTURE.md](docs/ARCHITECTURE.md) explains how the parts fit together. What you contribute is
under the [MIT licence](LICENSE).
