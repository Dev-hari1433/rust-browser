# Rust Browser

A privacy-first browser for Android. Pages are drawn by [GeckoView](https://geckoview.dev),
the engine of Firefox. A core in Rust decides what happens around them, and the interface is
written in Kotlin with Jetpack Compose.

**Status:** every feature of [PRODUCTION_PLAN.md](PRODUCTION_PLAN.md) is built and is tested on
emulators with the release APK. Its gates on real phones are still open; [PROGRESS.md](PROGRESS.md)
says what has been tried and what has not.

What it does: tabs and private tabs, seven search engines and your own ones, bookmarks, history,
downloads that go on after a break, pages saved for reading offline, reader mode, find in page,
an ad and tracker blocker, secure connections only, link cleaning, encrypted DNS if you want it,
dark websites, your own scripts and styles, and pages that explain what went wrong.

## Layout

| Path | What it is |
|---|---|
| `crates/browser-core` | Address bar, search engines, page loads, error and crash reports, tabs, settings |
| `crates/browser-engine` | What the core asks of an engine and hears from it. No engine is in it |
| `crates/browser-ffi` | The library the app loads, with Kotlin bindings by UniFFI |
| `crates/browser-net` | Block lists, downloads, encrypted DNS, link cleaning, the network check |
| `crates/browser-storage` | Bookmarks, history and downloads in SQLite |
| `crates/browser-reader`, `browser-ext` | Reader mode; user scripts, styles and dark websites |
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
or environment variables. [RELEASE.md](RELEASE.md) says how GitHub does it.

## Test the release

The tests need no special build of the browser. Install both APKs and run them:

```sh
adb install app/build/outputs/apk/release/app-release.apk
./gradlew :e2e:installDebug
adb shell am instrument -w dev.rustbrowser.e2e/androidx.test.runner.AndroidJUnitRunner
```

They use every feature by hand, so to speak: they tap, type and look at the screen, and a small
website inside the test app reports what really arrived there. They also open real sites, and
turn on airplane mode to prove that the same checks fail then. They delete the browser's data.
Emulators are an early warning only: a milestone is done when it works on a real phone. See
the contract in section 4 of the plan.

## Addresses for testing

Type them into the address bar. Pages cannot open them.

| Address | What happens |
|---|---|
| `about:net` | Goes to a site step by step, and shows what the last page load reported |
| `about:perf`, `about:adblock`, `about:version`, `about:inspector` | Memory and speed, block lists, versions, requests and console |
| `about:crashcontent` | The page crashes, the browser stays |
| `about:crash-rust` | Rust panics, the browser stays |
| `about:crash-engine` | The browser acts as if the engine was lost, and offers to restart |
