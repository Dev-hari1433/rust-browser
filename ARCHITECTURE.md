# Architecture

This is how Milestone 1 works. Where it is going is in [PRODUCTION_PLAN.md](PRODUCTION_PLAN.md).

```
 Compose UI  BrowserScreen, Toolbar, ErrorPage
                 |  ^ StateFlow<PageView>
             BrowserController ------------ EnginePort ---- GeckoEngine
                 |  ^                       (interface)       |   ^
 ================|==|=========== FFI                          |   | events
 browser-ffi  Browser (UniFFI)                          GeckoSession, GeckoView
                 |                                            |
 browser-core  PageLoad, resolve_input, error_report    Gecko's own processes
```

- The user's wishes go to `BrowserController`. It asks Rust what they mean and tells the engine.
- The engine's events go to Rust. `PageLoad` turns them into one `PageView`, which is all the
  interface knows.
- `GeckoEngine` is the only file that knows GeckoView, together with `EngineErrors.kt`.

## Every load ends

`PageLoad` (`crates/browser-core/src/load.rs`) guarantees it, with time passed in from outside:

| Situation | What the user sees |
|---|---|
| Nothing shown after 15 s | "Still waiting for …" with Stop and Details; the load goes on |
| Nothing shown after 60 s | The engine is stopped, "The site takes too long to answer" |
| Shown, but something never finishes | The bar goes away after 15 s without progress |
| The engine ends a load without a reason | An error after 1 s, or the page before it |

## Threads

Everything in the app happens on Android's main thread, as GeckoView requires. Rust only
computes there, which takes microseconds. Crash reports and the hash of the APK are read on
background threads. Networking, layout and drawing are in Gecko's own threads and processes.

Android creates `BrowserApplication` in each of Gecko's processes, so it must not start anything
by itself.

## What fails, and what happens then

| What | Handling |
|---|---|
| Rust panics | UniFFI throws `InternalException`; `BrowserController.ask` catches it, shows a message and goes on. A report is written |
| The engine throws | `BrowserController.engine` does the same |
| A page's process crashes or is ended by Android | An error page; Try again opens the session anew. After a kill in the background, the page comes back with the app |
| The native library or the engine cannot start, or the engine shuts down | A full screen with Restart. `RestartActivity` runs in a process of its own, ends all others and starts the app again, because Gecko starts only once per process |
| No file picker, or the home screen refuses a shortcut | A message |

Native crashes are read from Android at the next start, with their stack from Android 12 on
(`tombstone.rs`).

## Error reports

`error_report` lists host, `LoadError`, the engine's error, HTTP status, TLS, times and the state
of the network, but never the whole address. GeckoView does not tell apps the HTTP status or
Gecko's own error name. The built-in extension in `assets/observer` does; it only listens, and
pages load without it.

## Choices

- **DNS:** the phone's own (`TRR_MODE_OFF`). Never "only encrypted" by default, because networks
  that block the server would then block every page.
- **GeckoView** is pinned to an exact stable release. It needs `compileSdk` 37.2.
- **Panics unwind** in release builds, because containing them depends on it.
- **Native libraries are compressed** in the APK, which halves the download. All of them are laid
  out for memory pages of 16 KB; `.github/check-alignment.sh` checks every build.
