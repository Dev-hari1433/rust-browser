# Architecture

```
 Kotlin      BrowserScreen (Compose)      BrowserSurfaceView
                    |  ^                     |        |
                    |  | StateFlow     touch |        | Surface
             BrowserEngine <-----------------+        |
 ===================|==^==============================|=========== FFI
 browser-ffi   Browser (UniFFI)              NativeSurface.attach (JNI)
                    |  ^ BrowserListener              |
               controller: commands in, state out     |
                 |     |      |                       |
 browser-core  tabs    |   browser-net  policy, blocker, proxy, downloads
              browser-storage ^  browser-reader, -ext |
                 |            |                       |
 browser-engine  EngineHandle | asks before each load |
                 |            |                       v
               ServoBackend: Servo ---- EGL / GLES ---- ANativeWindow
```

`browser-core`, `browser-net`, `browser-storage`, `browser-reader` and `browser-ext` know
nothing about Servo or Android, so their tests run in seconds. `browser-engine` hides Servo behind the `RenderBackend` trait. `browser-ffi`
is the only crate Kotlin sees.

## Threads

| Thread | Runs | Waits on |
| --- | --- | --- |
| Android main | Compose, input, lifecycle | the system |
| `browser-core` | a tokio runtime with one worker: the controller, which owns the tabs, and the notifier, which calls Kotlin | channels |
| `browser-net` | a tokio runtime with two workers: the local proxy, DNS, downloads, filter lists, reader mode, the performance log | sockets and channels |
| `browser-engine` | Servo's event loop, layout results, compositing, GL. Owns every Servo object. 8 MB stack | one `mpsc` channel |
| `browser-vsync` | an `ALooper` with `AChoreographer`: one tick per display frame while something animates | the display |
| Servo's own | script, layout, network, fonts, WebRender | |

**The UI thread never waits.** `BrowserEngine` offers two ways to call Rust. `send` is for
functions that only put a message in a queue. `query` is for those that return something
from the database or the network, and runs them on `Dispatchers.IO`. The constructor also
runs there, and whatever the UI sends in the meantime is replayed in order.

**Waking the engine.** Servo calls `EventLoopWaker` from its own threads. The waker posts
one message to the engine's channel, and posts no second one until the first is handled,
so a burst of events costs one wake-up. The engine then spins Servo's event loop and
paints if a new frame is ready. When nothing happens, the thread sleeps.

**Frames.** Servo asks a `RefreshDriver` when to produce the next frame. On Android that
is `browser-vsync`, so animation and scrolling run at the display's own rate, be it 60 or
120 Hz. Servo draws with WebRender through OpenGL ES directly into the `EGLSurface` of
the `SurfaceView`. Pixels are never copied to the CPU.

**Touch** skips the controller: `Browser.touch` posts straight to the engine. Servo
recognises taps, scrolling, pinching and flings from the raw touches, after the page has
had the chance to cancel them. Kotlin must therefore not detect flings as well, or the
page would scroll twice. `BrowserSurfaceView` keeps two gestures for the app and takes the
finger away from the page for them: a long press, and pulling down. Pulling only counts if
the page answered, when the finger was put down, that it is at its top.

## State

The controller is the only owner of the tabs. Commands and engine events arrive in its
queue and are handled one at a time. After each it publishes a complete `BrowserState`
in a `tokio::sync::watch` channel, so a slow UI skips intermediate states but always ends
up with the latest. One-off events, such as "show the keyboard", travel over the typed
`EventBus` (`tokio::sync::broadcast`).

**Prompts.** A dialog, menu, file picker or permission request gets an ID and travels to
Compose as a `Prompt`. The page waits until `answerPrompt` comes back with that ID. Only the
tab in front can ask, and switching tabs or leaving the page answers with "dismiss", so
that a page can neither hang forever nor speak through another one.

**The start page is not a page.** Compose draws it over the surface while `Tab.home` is set.
The page below stays loaded, so Back uncovers it without a request. Addresses such as
`about:perf` never reach Servo either: the controller turns them into a message that opens
a screen.

**Back** undoes one thing at a time: a dialog, sheet or screen, then the search in the page,
the reader, a step in the history, a tab that a link opened, and at last it leaves the app.
Compose handles the first ones, and the controller the rest, because only it knows them.

**Hibernation.** Every tab in memory holds a whole page. If there are more than
`max_live_tabs`, or Android calls `onTrimMemory`, the tabs that were used longest ago lose
their `WebView` but keep address, title, zoom and picture. Opening such a tab loads its
address again; Servo 0.9.0 cannot restore the back list.

## What is stored

| Where, under `files/browser` | What |
| --- | --- |
| `config.json` | the settings |
| `browser.db` | SQLite in WAL mode: bookmarks, history with a full-text index, choices per site, downloads, speed dial, saved pages, user scripts and styles, the count of blocked requests. The schema version is in `user_version` |
| `session.json`, `thumbnails/` | open tabs and their pictures |
| `saved/` | pages for reading offline, one file each |
| `crashes/` | the last ten crash reports, and how often the start failed |
| `filters/` | block lists, their `ETag`s and the compiled rules |
| `engine/` | Servo's cookies and site data |

**Private tabs** never reach any of these. Servo keeps their cookies and storage in a
separate set in memory, choices for sites live in `PrivateOverlay`, and thumbnails in a map.
All of it is dropped when the last private tab is closed. Files that the user downloads
from a private tab do stay, but not in the list of downloads.

**Deleting.** *Burn* closes all tabs and deletes history, cookies, site data and the cache.
In private tabs it does the same to them and leaves everything else alone. *Clear data*
lets the user choose. Servo deletes its part on its own thread, so the app says "done"
only when the engine has answered.

## The FFI boundary

| Object | Owner | Notes |
| --- | --- | --- |
| `Browser` | an `Arc`, held by the Kotlin wrapper | One per process, kept in `BrowserApplication`. Servo cannot be started twice |
| `BrowserListener` | Kotlin object, referenced by Rust | Called on `browser-core`; only updates flows |
| Records, strings | copied | Nothing is shared |
| `Surface` | the Android system | Used only during `NativeSurface.attach` |
| `ANativeWindow` | the engine, with its own reference | Released after the `EGLSurface` that uses it |

UniFFI generates everything except `NativeSurface.attach`, because UniFFI cannot pass a
Java object. That function receives a `Surface` and a *token*: a number that is looked up
in a table of live engines. A stale or invented token finds nothing. No pointer ever
reaches Java.

**Panics do not cross.** UniFFI wraps its functions in `catch_unwind`; the JNI function
does so itself. Panics inside the engine are caught on its thread and reported as a
crashed tab or, if Servo cannot go on, through `onEngineFailed`. `browser-ffi` is linted
against `unwrap`, `expect`, `panic!` and indexing. An abort or a memory error in native
code cannot be caught this way and ends the process.

## Surface lifecycle

Android destroys the window surface whenever the app is hidden, and it may do so in the
middle of a frame.

1. `surfaceChanged`, first time: Kotlin calls `NativeSurface.attach`. Rust takes its own
   reference to the `ANativeWindow` and queues it. The engine creates the EGL display,
   context and surface, starts Servo's painting, and loads what was waiting.
2. `surfaceChanged`, later: `resizeSurface`. Servo lays out again.
3. `surfaceDestroyed`: `detachSurface` is queued and the callback returns at once. A frame
   that is being drawn at that moment stays valid memory thanks to the reference; its
   buffers go nowhere. The engine then drops the `EGLSurface` and after it the window.
   **The GL context stays**, and with it textures and glyphs.
4. `surfaceChanged` after returning: the new window is bound to the old context, and the
   page appears without loading again.

`setVisible` follows the whole process, not one activity. It pauses pages in the
background and saves the session.

## Requests

Servo asks the engine before each request, through `WebResourceLoad`. The engine turns it
into a `RequestInfo` and asks `PolicyEngine`, which runs its policies in order:

- `HostBlocklist`: hosts from the settings, with their subdomains.
- `PrivateNetworkGuard`: a public page may not reach into the local network.
- `ContentBlocker`: EasyList and EasyPrivacy, matched by the `adblock` crate. Never blocks
  the page itself, and nothing on sites whose shield is off. It also supplies the CSS that
  hides empty ad frames, which is injected through Servo's `UserContentManager`.
- `HttpsUpgrade`: pages move to HTTPS, and insecure subresources are blocked. Loopback and
  private addresses are exempt.

- `TrackingParamPolicy`: pages open without `utm_*`, `gclid` and other parameters that only
  recognise people. Only for pages: what they load themselves may be signed.

**Search suggestions** are the one request that the user's typing causes. They are off until
turned on, never used in private tabs, and not sent for anything that looks like an address.

## What users add to pages

`browser-ext` decides what belongs to a page: scripts with `@match` rules like those of
Greasemonkey, styles for a site, and a style that darkens bright pages. The engine passes
it to Servo's `UserContentManager` before the page loads. There are no `GM_*` functions: a
script can do what the page itself can, and no more.

**Saved pages** are the document as it was on screen, with pictures, fonts and styles
written into it, and with a content policy that allows neither scripts nor the network. They
are fetched under the same rules as for the open page.

## Crashes

| What failed | What happens |
| --- | --- |
| A page | the tab says so and offers to load it again |
| Rust, caught at the FFI | the call does nothing, a report is written |
| Kotlin or native code | the app ends. The next start finds the reason (`ApplicationExitInfo` on Android 11 and later) and asks whether to share a report |
| The start, twice in a row | the last tab shows the start page instead of loading, so that a page that crashes the app cannot do it forever |

Reports stay on the device until the user shares one through Android's share sheet. There is
no server. `crash.rs` removes addresses, paths, long numbers and everything quoted from them.

## The local proxy

Servo 0.9.0 has no way to replace its DNS resolver, but it can use a proxy. So `browser-net`
runs one on a loopback port, and Servo is set up to use it for everything:

1. Servo asks it to `CONNECT` to a name. TLS runs through the tunnel, from Servo to the
   site; the proxy sees names, never contents.
2. The proxy resolves the name, with DNS over HTTPS (RFC 8484) if that is on.
3. It checks the **resolved addresses**. A public name that points into the local network
   is refused, which stops DNS rebinding. It then dials exactly the address it checked.

The proxy demands a random password, so other apps on the phone cannot use it. It also runs
when DNS over HTTPS is off, for the check in step 3. If it cannot start, the browser does
not start either: there is no way around it. In the mode "always", a failed private lookup
fails the page; in "when it works", the system's resolver is asked instead.

Downloads and filter updates use the same resolver and the same check.

## Release builds

| Part | Setting | Why |
| --- | --- | --- |
| Rust | `opt-level = 3`, thin LTO, one codegen unit | speed; fat LTO needs more memory than build machines have |
| Rust | `panic = "unwind"` | a bug in one call must not end the app. `abort` would turn off every `catch_unwind` above |
| Native libraries | segments aligned to 16 KB | newer phones use such memory pages. NDK 28 does it, and `check-release.sh` checks it |
| Kotlin | R8 with resource shrinking | size. `proguard-rules.pro` keeps what JNA finds by reflection and the name that Rust exports |

The instrumented tests need a debug build. What only R8 can break is found by
`.github/smoke-test.py`: it starts the minified app on each emulator, opens a page, follows
a link and reads the history, all from outside.

## Decisions worth knowing

- **HTTPS upgrades use a small page** that calls `location.replace`. Servo does not follow
  a redirect made up by the embedder.
- **Certificate errors** show a page of ours that explains the problem. Going on anyway is
  a choice for one host until the app is closed. The certificate viewer opens a connection
  of its own, because Servo does not hand out the certificate.
- **`third_party/` holds patched copies of Servo and WebRender crates.** Each has a README or a
  comment that says what was changed and why. Drop them once Servo has a fix.
- **Reader mode loads the page again** and answers with the article only, sanitized and with
  scripts off. That way it has the site's address, and going back works.
- **TalkBack** sees virtual views (`PageAccessibility`) made from Servo's accessibility tree.
  The tree is only built while a screen reader is on.
- **Uploads are copied** into the cache first, because Servo opens files by path and Android
  only lends streams. The copies are deleted at the next start.
- **`TMPDIR` is set in Kotlin** before the native library loads, because Rust's default is
  not writable for Android apps.
- **Logs.** Servo logs at `warn` and above, so that addresses do not end up in logcat.
