# Rust Browser

A privacy-first browser for Android. Pages are drawn by [GeckoView](https://geckoview.dev),
the engine of Firefox. A core in Rust decides what happens around them, and the interface is
written in Kotlin with Jetpack Compose.

**Status: Milestone 1 of [PRODUCTION_PLAN.md](PRODUCTION_PLAN.md).** One page at a time, with
an address bar, search, Back, Reload, Stop, error pages that explain themselves, and recovery
from crashes. Tabs, bookmarks, ad blocking and downloads come in later milestones; their Rust
half is already here and tested, but the app does not use it yet.

## Layout

| Path | What it is |
|---|---|
| `crates/browser-core` | Address bar, search engines, page loads, error and crash reports, tabs, settings |
| `crates/browser-ffi` | The library the app loads, with Kotlin bindings by UniFFI |
| `crates/browser-net`, `-storage`, `-reader`, `-ext` | For later milestones: filters, downloads, SQLite, reader, user scripts |
| `android/app` | The app |
| `android/e2e` | Tests that use the finished release APK from outside |

## Build

You need the Android SDK (platform 37.2, NDK 29.0.14206865), Java 17, Rust through `rustup`, and
`cargo install cargo-ndk`.

```sh
cargo test --workspace                       # the Rust half, on any computer
cd android
./gradlew :app:assembleRelease               # for phones, ARM64
./gradlew -Pabi=x86_64 :app:assembleRelease  # for emulators
```

Without a key, releases are signed with the debug key. With one, set `RELEASE_STORE_FILE`,
`RELEASE_STORE_PASSWORD`, `RELEASE_KEY_ALIAS` and `RELEASE_KEY_PASSWORD`, as Gradle properties
or environment variables.

## Test the release

The tests need no special build of the browser. Install both APKs and run them:

```sh
adb install app/build/outputs/apk/release/app-release.apk
./gradlew :e2e:installDebug
adb shell am instrument -w dev.rustbrowser.e2e/androidx.test.runner.AndroidJUnitRunner
```

They open real sites, and they turn on airplane mode to prove that the same checks fail then.
Emulators are an early warning only: a milestone is done when it works on a real phone. See
the contract in section 4 of the plan.

## Addresses for testing

Type them into the address bar. Pages cannot open them.

| Address | What happens |
|---|---|
| `about:crashcontent` | The page crashes, the browser stays |
| `about:crash-rust` | Rust panics, the browser stays |
| `about:crash-engine` | The browser acts as if the engine was lost, and offers to restart |
