<div align="center">

<img src="docs/images/banner.webp" alt="Rust Browser for Android" width="100%">

<br><br>

**A private, ad-blocking web browser for Android.**<br>
Pages by [GeckoView](https://geckoview.dev), the engine of Firefox. Decisions by a core written in Rust.<br>
Interface in Kotlin and Jetpack Compose.

[![Android](https://github.com/Dev-hari1433/rust-browser/actions/workflows/android.yml/badge.svg?branch=main)](https://github.com/Dev-hari1433/rust-browser/actions/workflows/android.yml)
[![Release](https://img.shields.io/github/v/release/Dev-hari1433/rust-browser?include_prereleases&color=FF5722&label=release)](https://github.com/Dev-hari1433/rust-browser/releases)
[![Downloads](https://img.shields.io/github/downloads/Dev-hari1433/rust-browser/total?color=FF8A00)](https://github.com/Dev-hari1433/rust-browser/releases)
[![License: MIT](https://img.shields.io/badge/license-MIT-6366F1)](LICENSE)

![Android 8+](https://img.shields.io/badge/Android-8.0%2B-3DDC84?logo=android&logoColor=white)
![Rust](https://img.shields.io/badge/Rust-2024-B7410E?logo=rust&logoColor=white)
![Kotlin](https://img.shields.io/badge/Kotlin-Jetpack%20Compose-7F52FF?logo=kotlin&logoColor=white)
![GeckoView](https://img.shields.io/badge/GeckoView-162-FF7139?logo=firefoxbrowser&logoColor=white)

[**Download**](#download) ·
[Screenshots](#screenshots) ·
[Features](#features) ·
[How it works](#how-it-works) ·
[Build](#build-from-source) ·
[Contribute](#contributing)

</div>

---

## Download

**[Get the newest APK from Releases](https://github.com/Dev-hari1433/rust-browser/releases)**. It needs
Android 8 or newer and a 64-bit ARM phone, which nearly all current ones are.

1. Download the `.apk` file and open it.
2. Allow your browser or file manager to install apps, when Android asks.
3. Compare the file with `SHA256.txt` of the release, if you want to be sure.

> [!NOTE]
> Version 0.6.0 is a **preview**. It is signed with a debug key and is not on Google Play yet. You will
> have to uninstall it once before the first signed release, which deletes its bookmarks and settings.

## Screenshots

<table>
<tr>
<td align="center" width="33%"><img src="docs/images/start.webp" alt="Start page: Your sites and what was blocked" width="250"><br><b>Start page</b><br><sub>Your sites and what was blocked</sub></td>
<td align="center" width="33%"><img src="docs/images/shields.webp" alt="Shields: See and choose what a site may do" width="250"><br><b>Shields</b><br><sub>See and choose what a site may do</sub></td>
<td align="center" width="33%"><img src="docs/images/tabs.webp" alt="Tabs: Pictures of every page" width="250"><br><b>Tabs</b><br><sub>Pictures of every page</sub></td>
</tr>
<tr>
<td align="center" width="33%"><img src="docs/images/reader.webp" alt="Reader mode: Only the article" width="250"><br><b>Reader mode</b><br><sub>Only the article</sub></td>
<td align="center" width="33%"><img src="docs/images/menu.webp" alt="Menu: What you need most on top" width="250"><br><b>Menu</b><br><sub>What you need most on top</sub></td>
<td align="center" width="33%"><img src="docs/images/settings.webp" alt="Settings: Make it yours" width="250"><br><b>Settings</b><br><sub>Make it yours</sub></td>
</tr>
</table>

<sub>Taken from the release APK on an Android 14 emulator. Text and photo in the reader are from Wikipedia's article
<a href="https://en.wikipedia.org/wiki/Lighthouse">Lighthouse</a>, which names authors and licences.</sub>

## Features

**Privacy**

- Blocks ads and trackers with eleven filter lists that update themselves; ten come with the app
- Shields panel for every site: what was blocked, Standard or Aggressive, scripts, fingerprinting,
  cookie notices
- HTTPS first, or HTTPS only; tracking parts are cut from links
- Encrypted DNS if you want it, never forced on you
- Private tabs in a session of their own, deleted with one tap and kept out of screenshots
- No account, and no telemetry in the app. Crash reports stay on the phone until you share them

**YouTube and video**

- Takes ads out of YouTube's own answers before its player sees them
- Hides Shorts, promoted videos, members-only videos and Playables, if you like
- Full screen, background play, picture-in-picture, and controls on the lock screen

**Everyday browsing**

- Bars that slide away while you read; address bar at the top or at the bottom
- Swipe the address bar to change tabs, pull down to reload, swipe from the edge to go back
- Tabs as pictures or as a list, with undo
- Start page with your sites, statistics, seven search engines and your own ones
- Downloads that go on after a break, and pages saved for reading offline
- Reader mode, find in page, zoom, desktop sites, dark and black themes, colors from your wallpaper

**For the curious**

- Your own scripts and styles for any site
- Error pages that say what really went wrong, with a report to copy
- `about:net`, `about:perf`, `about:adblock` and `about:inspector`

## How it works

```mermaid
flowchart TB
    UI["<b>Interface</b><br>Kotlin, Jetpack Compose"]
    Core["<b>Rust core</b><br>tabs, page loads, search, settings"]
    Net["<b>browser-net</b><br>filter lists, downloads, encrypted DNS"]
    Store["<b>browser-storage</b><br>bookmarks, history, SQLite"]
    Gecko["<b>GeckoView</b><br>pages, in processes of their own"]
    Ext["<b>Built-in extension</b><br>asks before every request"]

    UI <-->|UniFFI| Core
    Core --> Net
    Core --> Store
    UI <--> Gecko
    Gecko <--> Ext
    Ext -->|"allow, block or change?"| Net
```

The interface says what you want, the Rust core decides, and the engine does it. For each request of a
page, the extension asks the block lists in Rust. An answer takes 50 ms at most, or the page goes on
without it, so the blocker can never hold up a page. A fault in Rust becomes a message and not a crash.

| Path | What it is |
|---|---|
| [`android/app`](android/app) | The app |
| [`android/e2e`](android/e2e) | Tests that use the finished release APK from outside |
| [`crates/browser-core`](crates/browser-core) | Address bar, search engines, page loads, reports, tabs, settings |
| [`crates/browser-net`](crates/browser-net) | Filter lists, downloads, encrypted DNS, link cleaning |
| [`crates/browser-storage`](crates/browser-storage) | Bookmarks, history and downloads in SQLite |
| [`crates/browser-reader`](crates/browser-reader), [`browser-ext`](crates/browser-ext) | Reader mode; own scripts, styles and dark websites |
| [`crates/browser-engine`](crates/browser-engine), [`browser-ffi`](crates/browser-ffi) | What the core asks of an engine; the library the app loads |

More: [Architecture](docs/ARCHITECTURE.md) · [Progress and what is not proven](docs/PROGRESS.md) ·
[Production review](docs/PRODUCTION_REVIEW_REPORT.md) · [Changelog](CHANGELOG.md)

## Build from source

You need the Android SDK (platform 37.2, NDK 29.0.14206865), Java 17, Rust through
[rustup](https://rustup.rs), and `cargo install cargo-ndk`.

```sh
git clone https://github.com/Dev-hari1433/rust-browser.git
cd rust-browser
cargo test --workspace                       # the Rust half, on any computer

cd android
./gradlew :app:assembleRelease               # for phones, ARM64
./gradlew -Pabi=x86_64 :app:assembleRelease  # for emulators
```

The APK is in `android/app/build/outputs/apk/release/`. Without a key of your own it carries the debug
key; [RELEASE.md](docs/RELEASE.md) says how to sign.

## Tests

344 Rust tests, unit tests of the app, and 67 end-to-end tests. Those need no special build: they install
the minified release APK, tap and type like a person, and look at the screen. They open real sites, and
turn on airplane mode to prove that the same checks can fail.

```sh
cd android
adb install app/build/outputs/apk/release/app-release.apk
./gradlew :e2e:installDebug
adb shell am instrument -w dev.rustbrowser.e2e/androidx.test.runner.AndroidJUnitRunner
```

> [!WARNING]
> They delete the data of the browser on that device.

What cannot be proven on an emulator is [listed openly](docs/PRODUCTION_REVIEW_REPORT.md#not-proven-here).
YouTube with sound is one of these, because YouTube asks emulators to prove that they are a person.

## Contributing

Bug reports, ideas and pull requests are welcome. Start with [CONTRIBUTING.md](CONTRIBUTING.md), or
[open an issue](https://github.com/Dev-hari1433/rust-browser/issues/new/choose). Please report security
problems [in private](SECURITY.md).

## License

The code of this project is under the [MIT licence](LICENSE).

It stands on the work of others, which keeps its own licences: GeckoView by Mozilla (MPL 2.0),
[adblock-rust](https://github.com/brave/adblock-rust) by Brave (MPL 2.0), and the
[filter lists](crates/browser-net/lists/README.md) of EasyList, uBlock Origin and AdGuard (GPL 3.0, or
CC BY-SA for EasyList).

Rust Browser is an independent project. It is not connected with the Rust Foundation, Mozilla, Brave or
Google. Their names belong to them.
