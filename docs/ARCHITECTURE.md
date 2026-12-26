# Architecture

Why it is built like this is in [PRODUCTION_PLAN.md](PRODUCTION_PLAN.md).

```
 Compose UI     BrowserScreen and the screens, sheets and prompts around it
                    |  ^ StateFlow of BrowserState, settings, downloads, prompts
                BrowserEngine ---------------- Engine ------ GeckoEngine, Page, PageEvents,
                    |  ^                    (interface)      PagePrompts, PageExtension
 ===================|==|============ FFI                           |   ^
 browser-ffi    Browser, controller                         GeckoSession, GeckoView
                    |                                              |
 browser-core, -engine, -net, -storage, -reader, -ext       Gecko's own processes
```

- The user's wishes go to `BrowserEngine`, and from there to the controller in Rust. It knows the
  tabs, decides, and tells the engine what to do in the form of an `EngineCall`.
- The engine's events go to Rust. `PageLoad` turns them into the state of a tab, which is all the
  interface knows.
- Only the `engine` package knows GeckoView.

## Between pages and rules

GeckoView leaves requests, cookies and changes to pages to extensions. The built-in one in
`assets/extension` decides nothing itself. For each request it asks the app, and Rust answers from
the block lists: allow, cancel, or another address, for HTTPS and cleaned links. It also puts
styles and scripts into pages, and reports HTTP status, Gecko's names for errors and the console.

A request waits 50 ms at most and then goes on as if there were no rules. The answer still counts
when it comes later: the answer of the server waits up to a second for it, so what had to be stopped is cancelled before
its data reaches the page. Whole
pages wait longer, because their answer can be to use HTTPS instead. After five requests in a row
without an answer, nothing is asked for 30 seconds, and the user is told.

## Ads

| Layer | Where | What |
|---|---|---|
| Network | `browser-net`, asked by `background.js` | Nine lists that are updated; eight come with the app. Standard spares what is needed by pages; Aggressive also blocks first-party ads and hides more |
| Scripts | `extension/youtube/ads.js`, in YouTube's own world before its scripts | Takes the ads out of the answers that describe a video, passes what still gets through, removes the complaint about ad blockers |
| Looks | Rules of the lists, `extension/youtube/*.css` | Hides empty places, and on request Shorts, promoted videos, members-only videos and Playables |

YouTube sends ads and video in the same answers from the same servers, so its requests are never
blocked for their address alone. What is chosen in the Shields panel is kept per site in
`browser-storage`; the numbers are counted in Rust, those of private tabs only in memory. Data and
time saved are estimates from the number of requests.

## Bars, videos and touches

- The page always has the full height and lies behind the bars. GeckoView is told how much of it they
  cover (`setDynamicToolbarMaxHeight`, `setVerticalClipping`), so nothing is laid out while they
  move. `PageTouches` asks GeckoView what a touch meant to the page before it scrolls the bars,
  reloads or turns the page.
- `PageMedia` follows what a page plays. `MediaControls` shows it to Android as a media session, and
  `MediaService` keeps it alive in the background. `VideoWindow` makes the small window.

## Every load ends

`PageLoad` (`crates/browser-core/src/load.rs`) guarantees it, with time passed in from outside:

| Situation | What the user sees |
|---|---|
| Nothing shown after 15 s | "Still waiting for …" with Stop and Details; the load goes on |
| Nothing shown after 60 s | The engine is stopped, "The site takes too long to answer" |
| Shown, but something never finishes | The bar goes away after 15 s without progress |
| The engine ends a load without a reason | An error after 1 s, or the page before it |

## Threads

GeckoView is used on Android's main thread, as it requires. The controller in Rust has a thread
of its own, and so have the database, the block lists and downloads. Kotlin asks them from
background threads and gets news through flows. Networking, layout and drawing are in Gecko's own threads and processes.

Android creates `BrowserApplication` in each of Gecko's processes, so it must not start anything
by itself.

## What fails, and what happens then

| What | Handling |
|---|---|
| Rust panics | UniFFI throws `InternalException`; `BrowserEngine` catches it, shows a message and goes on. A report is written |
| The engine throws | `BrowserEngine` does the same |
| A page's process crashes or is ended by Android | An error page; Try again opens the session anew. After a kill in the background, the page comes back with the app |
| The native library or the engine cannot start, or the engine shuts down | A full screen with Restart. `RestartActivity` runs in a process of its own, ends all others and starts the app again, because Gecko starts only once per process |
| No file picker, or the home screen refuses a shortcut | A message |

Native crashes are read from Android at the next start, with their stack from Android 12 on
(`tombstone.rs`).

## Services

Android ends the whole app for small mistakes with foreground services, so both services go
through `ForegroundWork`, which says what the rules are. A service ends itself, and only with the
number of the latest start. Each attempt of a download has a number, too: what an earlier one
still reports is ignored.

## Error reports

`error_report` lists host, `LoadError`, the engine's error, HTTP status, TLS, times and the state
of the network, but never the whole address. The HTTP status and
Gecko's own error name come from the extension; pages load without it too.

## Choices

- **DNS:** the phone's own (`TRR_MODE_OFF`). Never "only encrypted" by default, because networks
  that block the server would then block every page. "Always, or load nothing" is a choice.
- **Private tabs** are Gecko's private sessions in one context that is deleted with the last of
  them, and their window is kept out of screenshots.
- **GeckoView** is pinned to an exact stable release. It needs `compileSdk` 37.2.
- **Panics unwind** in release builds, because containing them depends on it.
- **Native libraries are compressed** in the APK, which halves the download. All of them are laid
  out for memory pages of 16 KB; `.github/check-alignment.sh` checks every build.
