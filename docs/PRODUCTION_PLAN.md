# Production plan

Status: **approved by the owner on 25 December 2026, Path A (GeckoView with our Rust core). Later that day the owner asked for all milestones to be built and tested end to end first, and will then try them on the phone together. So Gates 1 to 4 are all still open on the phone.**

The audit below describes commit `66af48d` (PR 3), Servo 0.9.0 and surfman 0.14.0. PR 3 stays open and unmerged. Path A is a fresh branch from `main` that takes over the engine-free Rust crates of PR 3.

**Adjustments made with the approval**

1. **Engine version.** The newest *stable* GeckoView 162.0.x on Mozilla's Maven, pinned exactly. Never Nightly or Beta. Every library in the APK, Gecko's included, is checked for 16 KB page alignment on `arm64-v8a` in every build.
2. **DNS.** The app starts with the phone's own DNS (`TRR_MODE_OFF`). When encrypted DNS becomes a choice in Milestone 3, its default is at most `TRR_MODE_FIRST`, which falls back by itself. `TRR_MODE_ONLY` is never a default, so a network that blocks Cloudflare cannot stall pages.
3. **Diagnostics on the phone.** The error page of Milestone 1 has "Technical details", which open and close, and a "Copy error report" button: host, typed `LoadError`, HTTP or TLS error and network state. No USB cable is needed.

**In short**

- No log from the phone exists yet, so the exact cause on that phone is **not proven**. The audit found one fault that matches "every site loads nothing" exactly (R1), and several others that real phones can trigger and our emulators cannot.
- The tests were the bigger failure. The ARM64 app that was installed had **never been run anywhere** before it was handed over, and the search engine test passes even on an error page.
- Path A, GeckoView, was recommended and is approved. The faults below are listed for both paths, as they were found.

How sure each finding is:

| Mark | Meaning |
|---|---|
| **Confirmed** | The code does this for certain, or it was measured |
| **Suspect** | The code allows it; whether it happened on this phone needs the phone's log |
| **Clear** | Checked, no fault found |

---

## 1. Root cause findings

### 1.1 The path from typing to pixels

| Step | Where | Result |
|---|---|---|
| Text field → `open` / `searchWith` | `ui/Toolbar.kt:366`, `ui/BrowserScreen.kt:108-113` | Clear |
| Text → address | `browser-core/src/omnibox.rs:23-55`, `search.rs:129-142` | Clear for `weather` and `https://example.com`; see R9 |
| Session → engine command | `browser-ffi/src/controller.rs:799-820` | Clear |
| **Engine has a window to draw into** | `browser-engine/src/surface.rs:174-187` | **R1** |
| Request policies | `browser-net/src/policy.rs:99-113`, `browser-engine/src/page.rs:459-534` | R6 |
| Proxy → DNS → TCP | `browser-net/src/proxy.rs:102-140`, `resolver.rs:107-146` | **R2, R3, R4** |
| TLS → HTTP | `third_party/servo-net/connector.rs:718-745` | R3 |
| Frame on screen | `servo_backend.rs:360-387`, `surface.rs:167-172` | R1, R6 |

`weather` becomes `https://duckduckgo.com/html/?q=weather`, and the unit tests cover every built-in engine. The fault is not in building the address.

### 1.2 Why pages load nothing

**R1. If the graphics driver refuses the window, every page waits forever, without any message.**
*Silent waiting: Confirmed. That this phone's driver refused: Suspect, and the best match for the symptom.*

1. Servo's graphics library asks the driver for a configuration that supports `PBUFFER_BIT` (off-screen drawing). It never asks for `WINDOW_BIT` (`surfman-0.14.0/src/hardware_buffer/device.rs:121`).
2. It then uses that configuration for the app's window, and panics if the driver says no (`surface/android_surface.rs:158`, `assert_ne!(egl_surface, NO_SURFACE)`). EGL lets a driver refuse this. Many drivers offer configurations that do both, so it works on some phones and not on others.
3. Our code catches the panic (`surface.rs:154-157`), but the engine thread only writes a log line (`engine_thread.rs:82-84`).
4. Every load is parked until a window exists (`servo_backend.rs:179-182`) and is only released after a successful attach (`servo_backend.rs:111-130`). It never comes. All search engines and all addresses behave the same: a progress bar and an empty page.
5. The view believes it is attached and never tries again (`BrowserSurfaceView.kt:64-71`).

The caught panic is written to the app's own crash reports (`logging.rs:28-38`), so **Settings → Crash reports on the phone can prove or rule this out in a minute.**

**R2. A network that blocks Cloudflare's DNS costs 5 seconds for every host name, every time.** *Confirmed by measurement; Suspect for this phone.*

Encrypted DNS is on by default (`config.rs:124-125`) and always tried first (`resolver.rs:121-134`). Nothing remembers that it failed. Measured with a DNS server that accepts connections and never answers:

| Lookup | Time |
|---|---|
| example.com | 5.00 s |
| www.google.com | 5.00 s |
| www.gstatic.com | 5.00 s |
| example.com again | 5.00 s |

A page that finds new hosts step by step stays blank through several of these. In the worst case one connection takes 30 s: 5 s encrypted DNS, 10 s system DNS (`resolver.rs:200`), 15 s connecting (`resolver.rs:27`).

**R3. Changing between Wi-Fi and mobile data leaves dead connections in use.** *Missing handling Confirmed; effect on this phone Suspect.*

`networkChanged` only clears the DNS cache (`browser-ffi/src/browser.rs:332-334`). It keeps the open HTTP/2 connection to the DNS server, the tunnels in the proxy (`proxy.rs:139`, no idle limit) and Servo's own pool (`connector.rs:727-744`, no HTTP/2 ping). Requests on a dead connection wait until the system gives up on it. An emulator never changes networks.

**R4. The real reason for a network failure is thrown away.** *Confirmed.*

DNS failure, refused connection and timeout all become `502` from our proxy, logged at debug level only (`proxy.rs:125-131`). The error page and the engine event cannot say which one it was: `page_failed` carries one yes/no about certificates (`browser_hooks.rs:40`, `page.rs:205-210`). There is no limit on the wait for the proxy's answer or for a server that connects and then stays silent.

**R5. Some names cannot be reached at all.** *Confirmed.*

- A public name that DNS points at a private address is refused with `403` (`resolver.rs:137-142`). That stops attacks, but also breaks company, hotel and filtered networks, with no explanation or way past it.
- If encrypted DNS says a name does not exist, the system's DNS is not asked (`resolver.rs:128-131` only covers other errors), so names that exist only inside a company network or VPN fail.
- DNS server addresses are built in for IPv4 only (`doh.rs:69-77`). On an IPv6-only network without translation, each lookup pays the R2 delay.
- IPv4 and IPv6 are otherwise handled correctly: both are raced, and the common NAT64 prefix used by mobile networks is accepted (`request.rs:134-149`). Clear.

**R6. A fault in the ad filter can stop the whole browser, and filtering competes with drawing.** *Confirmed.*

- `AdblockPolicy` has no error containment (`blocker.rs:219-240`). A panic there unwinds to the top of the engine thread, which then ends for good (`engine_thread.rs:50-55`). This is the opposite of failing open.
- Every request is decided on the thread that also draws and waits for the display (`servo_backend.rs:586-593`). A busy page delays its own requests, and heavy filtering drops frames.
- `HttpsUpgrade` has no fallback for sites without HTTPS. `TrackingParamPolicy` and `PrivateNetworkGuard` do not affect a typed search (`tracking.rs`, `policy.rs:267-271`). Clear.

### 1.3 Why the app crashes or stays broken

| # | Finding | Where | Sure? |
|---|---|---|---|
| R7 | After an engine failure the app says "Close the app and open it again". The engine can only start once per process (`engine_thread.rs:34-37`), and Back only moves the app to the background (`BrowserScreen.kt:126`), so reopening shows the same dead browser until Android ends the process | `BrowserEngine.kt:138` | Confirmed |
| R8a | Rust panics reach Kotlin as UniFFI's `InternalException`. `change` and startup catch only `BrowserException` and `UnsatisfiedLinkError`, `query` catches nothing, so any panic in such a call closes the app | `BrowserEngine.kt:180-183, 208, 221` | Confirmed |
| R8b | The file picker is opened without handling "no app can do this" | `ui/Prompts.kt:226` | Confirmed, rare |
| R8c | Adding to the home screen does not handle Android's exception when the app is no longer in front | `device/HomeScreen.kt:18` | Confirmed, rare |
| R8d | Reports of native crashes store no stack trace, although Android offers one from version 12 | `device/Crashes.kt:46` | Confirmed |
| R8e | All tabs share one process with the app, so a native crash in any page closes everything | design of Path B | Confirmed |
| R9 | `node.js` or `readme.md` is treated as a website, because any ending of two letters counts, and there is no fallback to a search | `omnibox.rs:85-87` | Confirmed, small |

**Buttons, menu, chips and Back.** I followed the handlers of the toolbar, menu, search chips and address tools, and the order of the Back handlers. Each is connected to a function. I found no dead handler in the code. In practice most of them do nothing useful when no page can load, so R1 or R2 makes them look dead. The specific UI bugs seen on the phone still need a description or a screenshot.

**R8 and ProGuard.** `proguard-rules.pro` keeps JNA, every UniFFI class and the native `NativeSurface.attach`. I found nothing that R8 wrongly removes, and the minified x86_64 app ran in the smoke test. The minified **ARM64** app is untested.

### 1.4 Why green tests hid this

| Gap | Where |
|---|---|
| Every emulator is x86_64. The ARM64 APK is built and uploaded, never started. ARM64 differs in the JavaScript compiler, memory handling (Android 11+ tags pointers) and all native libraries | `android.yml:259`, `208-209` |
| Graphics are software-rendered (SwiftShader). No Adreno or Mali driver was ever used | `android.yml:264` |
| The 53 app tests run the debug build | `emulator-test.sh` |
| The minified build only opens plain HTTP pages from a server on the test machine | `.github/smoke-test.py`, `PAGES` |
| `everySearchEngineIsReached` checks the address and "complete". An error page keeps the address and also completes, so it **passes when the search fails** | `StartPageTest.kt:197-208` |
| Networks never change, never block DNS and are never IPv6-only | — |

I reported "ready to merge" on that evidence. That was too strong.

### 1.5 What the phone can tell us

1. Settings → Crash reports: a report naming `NO_SURFACE` or `android_surface.rs` proves R1.
2. Settings → Private DNS → "Off: ask the network’s server", close the app fully, search again. If pages now load, it is R2.
3. Phone model, Android version, and Wi-Fi or mobile data.
4. Best: the phone on a USB cable to the PC with `adb logcat -s RustBrowser AndroidRuntime libc DEBUG`.

---

## 2. Path and target architecture

### 2.1 Path A or Path B

| | Path A: GeckoView | Path B: Servo 0.9.0 |
|---|---|---|
| Google, YouTube, Wikipedia | Firefox's engine, used on phones daily | Renders many sites, with visible errors |
| Sound and video | Yes | **None on Android**, so YouTube cannot pass Gate 1 |
| Cloudflare checks | Works like Firefox | Does not pass them, according to [a report on 0.9](https://hwbusters.com/news/servo-0-9-renders-google-docs-and-cuts-peak-memory-by-three-quarters-since-september/) |
| A page crashes | Its own process ends, the app stays | The app ends |
| Graphics drivers | Mozilla's workarounds and field experience | Ours to find and fix |
| R1 | Gone | Must patch surfman |
| R2, R3 | Gone for pages | Must rewrite the proxy |
| Security updates | New release about every four weeks | Ours to follow, plus 6 patched crates |
| Cost | Less Rust; engine code is replaced; ad filter needs a new connection | Everything stays; no end in sight on compatibility |

**Decision: Path A.** Gate 1 asks for YouTube and crash-free real sites, and Servo 0.9.0 cannot deliver sound or video on Android at all.

**What Path A gives up, plainly:**

- Rust no longer carries page traffic. Gecko does DNS, TLS and HTTP. Rust keeps the decisions, data, downloads list, filters and reader.
- Earlier rules about Servo (EGL surface reuse, `browser-vsync`, raw touch, one Servo per process) no longer apply, because GeckoView does that work. The others stay: nothing blocks the main thread, `browser-ffi` never panics into Kotlin, `browser-core`, `browser-net` and `browser-storage` stay free of Android and engine code.
- GeckoView offers no direct per-request callback to the app. Request blocking runs in a built-in extension.
- DNS rebinding protection becomes Gecko's local network access protection.
- App size must be measured again. The Servo version downloads at about 41.6 MB.

### 2.2 Diagram (Path A)

```mermaid
flowchart TB
  subgraph APP["App process"]
    UI["Kotlin / Compose UI<br/>toolbar, home, tabs, settings"]
    ENG["EnginePort (Kotlin interface)<br/>GeckoEngine: GeckoRuntime, GeckoSession, GeckoView"]
    FFI["browser-ffi (UniFFI)<br/>no panics cross here"]
    CORE["browser-core<br/>tabs, address bar, search engines, settings"]
    NET["browser-net<br/>filter lists, downloads, about:net probes"]
    STO["browser-storage<br/>SQLite: history, bookmarks, site settings"]
  end
  subgraph EXT["Extension process"]
    SHIELD["Built-in Shield extension<br/>webRequest + Rust filter as WebAssembly"]
  end
  subgraph CONTENT["Content processes"]
    PAGE["Web pages"]
  end
  subgraph GECKO["Gecko GPU and network code"]
    GPU["Drawing"]
    SOCK["DNS / DoH, TLS, HTTP/2, HTTP/3"]
  end
  UI -->|intents| FFI
  FFI -->|state| UI
  UI --> ENG
  FFI --> CORE
  CORE --> NET
  CORE --> STO
  FFI -->|commands: load, back, stop| ENG
  ENG -->|events: progress, error, security| FFI
  ENG <--> PAGE
  PAGE --> GPU
  PAGE --> SOCK
  SOCK <-->|allow or block| SHIELD
  NET -->|filter lists, counters| SHIELD
```

`EnginePort` is the only place that knows GeckoView. It has a fake for unit tests, and that fake never counts towards a gate.

### 2.3 Threads

| Thread | Does | Must not |
|---|---|---|
| Android main | Compose, all GeckoSession calls and callbacks | Read files, use SQLite, wait for Rust |
| `browser-core` (one) | Owns the session; handles inputs in order | Wait for the network |
| `browser-net` pool | Lists, downloads, probes | Touch the session directly |
| Storage pool | SQLite | — |
| Gecko's own | Pages, drawing, network, extension | Not ours to manage |

### 2.4 Processes and failures

| What fails | What the user sees | Handling |
|---|---|---|
| Page process crashes or is killed | "This page stopped" with Reload | `onCrash` / `onKill`: reopen the session from saved state |
| DNS, TLS, timeout, offline | Error page with the reason in plain words, Try again, and Details | `onLoadError` mapped to a typed `LoadError`; one table of texts |
| Nothing happens for 15 s | "Still waiting for example.com" with Stop and Details | Watchdog on every load; never an endless bar |
| Filter fault or slow answer | Page loads unfiltered; shield shows "off, error" | Fail open: any exception or missed deadline means allow |
| Rust panic | A message; the app goes on | `catch_unwind` in every export; Kotlin wrapper catches `InternalException` too |
| Runtime cannot start | Full-screen message with Restart (new process) and Share report | Real process restart, which fixes R7 |
| Database damaged | Moved aside, a new one is created, message shown | Never blocks startup |

### 2.5 Path B (not chosen, kept for the record)

Milestone 1 would have been: patch surfman to request `WINDOW_BIT` and to return errors; report attach failures and retry; put a circuit breaker on encrypted DNS; drop all connections on network change; decide requests off the drawing thread with fail-open; typed errors through the proxy. YouTube must then be removed from Gate 1.

---

## 3. Build plan

Each milestone is a working app on a real phone. At first, the next one was to start only after the gate had passed. Since the owner's decision of 25 December 2026 all four are built first, each with its release tests, and the gates are then checked on the phone together.

### Milestone 1. Real pages on a real phone (Gate 1)

1. **Phone facts** (model, Android version, network, old crash reports) are added here when the owner sends them. They do not hold up the work.
2. **Smallest possible spike:** GeckoView alone in a minified ARM64 app with one address field. It proves the R8 keep rules and the 16 KB alignment before anything else is built.
3. Pin the current *stable* GeckoView, 162.0.x; check its Android SDK needs against ours (`compileSdk` and `targetSdk` 36, `minSdk` 26). Firefox needs [Android 8 since version 144](https://blog.mozilla.org/futurereleases/2025/09/15/raising-the-minimum-android-version-for-firefox/), the same as ours.
4. `EnginePort` and `GeckoEngine`; connect address bar, state, Back, Reload, Stop.
5. Error pages with "Technical details" and "Copy error report", the 15-second watchdog, page crash recovery, process restart.
6. Panic and exception containment (R8a to R8d).
7. Remove `browser-engine`, the CONNECT proxy and Servo's patched crates from the app. They stay in git history.
8. Release build tests, among them airplane mode, in which every "page loads" check must turn red.
9. Hand over the minified ARM64 release APK with its SHA-256 and **stop** until the owner has tried Gate 1.

**Gate 1**, on the owner's phone with the minified release APK:

- [ ] Google, DuckDuckGo, Brave, Wikipedia and YouTube each show their real content; a YouTube video plays with sound
- [ ] `weather` and `https://example.com` both work on Wi-Fi **and** on mobile data
- [ ] Switching Wi-Fi → mobile data during use: the next page loads within 10 s
- [ ] Airplane mode, a wrong name and a bad certificate each show the right error page
- [ ] Scrolling Wikipedia and Google results: at most 5% slow frames, measured by Android
- [ ] 30 minutes of use, 0 crashes and 0 "not responding" in `ApplicationExitInfo`

### Milestone 2. Search, home and navigation

All 7 search engines and custom ones; default engine; speed dial; Back, Forward, Reload, Home; tabs with restore; private mode with Gecko's private sessions; bookmarks; history suggestions; address fix R9.

**Gate 2**

- [ ] Every engine shows results or its own robot check, checked by page content and named honestly in the report
- [ ] Every button, chip and menu item is in a list with the visible result it must have, and has been pressed on the phone
- [ ] Private tabs leave nothing in the database, on disk or in the recent apps picture
- [ ] Tabs return after Android has killed the app

### Milestone 3. Speed, privacy and power features

| Feature | How |
|---|---|
| Ad and tracker blocking | Built-in extension with `webRequest`; which asks Rust through native messaging. WebAssembly was not needed |
| Fail open | Every exception, missing list or answer over 50 ms means allow; repeated faults turn filtering off with a visible notice |
| Encrypted DNS | Gecko's own settings (`trustedRecursiveResolverMode`): off or `TRR_MODE_FIRST`, never `TRR_MODE_ONLY` by default |
| HTTPS only | Gecko's setting, with a "continue anyway" page |
| Link cleaning | Rust rules, applied to page navigations |
| Reader mode | `browser-reader` on the page's HTML |
| Downloads | Gecko's response goes to the download service, so sign-in cookies work |
| Find, zoom, desktop site | GeckoView's own functions |
| Saved pages, burn session | Existing Rust storage plus Gecko's `StorageController` |
| Force dark | Gecko's colour scheme setting first, our style sheet only for sites without a dark design |

**Gate 3**

- [ ] The same 20 real sites load with the filter on, off and **deliberately broken**
- [ ] Median load time with the filter on is no worse than with it off
- [ ] Each feature is used once on the phone with the release APK

### Milestone 4. Release hardening

- `about:net`: for each load the host, DNS answer and source, TLS version and certificate, HTTP version and status, time and final error. Built from Gecko's request data, plus an own step-by-step probe (DNS → TCP → TLS → HTTP) for a chosen host. Kept in memory only, never for private tabs, with a Share button.
- Crash reports with native stack traces.
- R8 rules checked by running all gate tests on the minified app.
- 16 KB alignment checked for every library, Gecko's included (supported by GeckoView [since version 144](https://mozilla.github.io/geckoview/javadoc/mozilla-central/org/mozilla/geckoview/doc-files/CHANGELOG)).
- Signing from GitHub secrets; no key in the repository. Release job builds AAB and APK from a tag.
- A monthly job that proposes the new GeckoView version, because browser security depends on it.

**Gate 4**

- [ ] Google Play internal test track: 7 days on real phones without a new crash type
- [ ] The signed file in the release is the one that passed the tests, compared by SHA-256

---

## 4. Anti-fake-test contract

1. **The file that is shipped is the file that is tested.** Minified ARM64 release APK, compared by SHA-256. Debug results never pass a gate.
2. **Real phones decide.** Emulators are an early warning only.
   - the owner's phone, by cable or wireless debugging from the PC.
   - Firebase Test Lab for others, one Adreno and one Mali phone at least. Its free plan allows [5 physical-device runs a day](https://firebase.google.com/docs/test-lab/usage-quotas-pricing). It needs a Google account of the owner's.
3. **Real HTTPS sites.** Google, DuckDuckGo, Brave, Wikipedia, YouTube and example.com, over the public internet. Local pages stay for exact checks but never count for a gate.
4. **"Loaded" has one definition.** All of these: the main response has HTTP status 200, the certificate is valid, the text expected from that site is on the page, no error page is shown, and the screenshot is not a single colour. An address or a "complete" state alone proves nothing.
5. **Every test must be able to fail.** Each gate test is also run in airplane mode and must turn red. The present search test would stay green.
6. **Bad networks are tested:** encrypted DNS blocked, IPv6 only, Wi-Fi to mobile data, very slow, server that never answers, offline.
7. **Other people's sites fail too.** One retry is allowed and is reported. A robot check is reported as a robot check, not as a pass.
8. **Reports name their limits.** Each says which phone, Android version, graphics chip, network and APK hash, and lists **what was not tested**. "Ready" is only said when the gate list is fully ticked.
9. **Evidence is attached:** screenshots from the phone, its log and the `about:net` export.

---

## 5. Decisions

| Decision | Result | By |
|---|---|---|
| Path A or B | Path A | the owner, 25 December 2026 |
| Anti-fake-test contract (section 4) | Approved, binding | the owner, 25 December 2026 |
| Milestone 1 | Approved, then stop for the phone test | the owner, 25 December 2026 |
| Order of work | Build Milestones 2 to 4 before the phone test, with the best possible end-to-end tests. Replaces the stop after Milestone 1 | the owner, 25 December 2026 |
| Deadline of the ad blocker | 2 s instead of 50 ms, see ARCHITECTURE.md | Open to change |
| PR 3 | Stays open and unmerged | the owner, 25 December 2026 |

Sources: [GeckoView settings](https://mozilla.github.io/geckoview/javadoc/mozilla-central/org/mozilla/geckoview/GeckoRuntimeSettings.Builder.html), [GeckoView extensions](https://source.firefox.dev/docs/mobile/android/geckoview/consumer/web-extensions.html), [GeckoView architecture](https://source.firefox.dev/docs/mobile/android/geckoview/contributor/geckoview-architecture.html).
