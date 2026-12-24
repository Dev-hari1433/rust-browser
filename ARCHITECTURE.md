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
                 |            |                       |
 browser-core  sessions    browser-net  policy        |
                 |            ^                       |
 browser-engine  EngineHandle | asks before each load |
                 |            |                       v
               ServoBackend: Servo ---- EGL / GLES ---- ANativeWindow
```

`browser-core` and `browser-net` know nothing about Servo or Android, so their tests run
in seconds. `browser-engine` hides Servo behind the `RenderBackend` trait. `browser-ffi`
is the only crate Kotlin sees.

## Threads

| Thread | Runs | Waits on |
| --- | --- | --- |
| Android main | Compose, input, lifecycle | the system |
| `browser-core` | a tokio runtime with one worker: the controller, which owns the tabs, and the notifier, which calls Kotlin | channels |
| `browser-engine` | Servo's event loop, layout results, compositing, GL. Owns every Servo object. 8 MB stack | one `mpsc` channel |
| `browser-vsync` | an `ALooper` with `AChoreographer`: one tick per display frame while something animates | the display |
| Servo's own | script, layout, network, fonts, WebRender | |

**The UI thread never waits.** Each call from Kotlin puts a message in a queue and
returns. The exception is the `Browser` constructor, which reads files and starts
threads, so `BrowserEngine` calls it on `Dispatchers.IO` and replays, in order, whatever
the UI asked for in the meantime.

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
page would scroll twice.

## State

The controller is the only owner of the tabs. Commands and engine events arrive in its
queue and are handled one at a time. After each it publishes a complete `BrowserState`
in a `tokio::sync::watch` channel, so a slow UI skips intermediate states but always ends
up with the latest. One-off events, such as "show the keyboard", travel over the typed
`EventBus` (`tokio::sync::broadcast`).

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
- `HttpsUpgrade`: pages move to HTTPS, and insecure subresources are blocked. Loopback and
  private addresses are exempt.

This is where the ad blocker of Phase 2 plugs in: implement `RequestPolicy`.

## Decisions worth knowing

- **HTTPS upgrades use a small page** that calls `location.replace`. Servo does not follow
  a redirect made up by the embedder.
- **DNS over HTTPS is not enforced.** Servo 0.9.0 offers no way to replace its resolver.
  The settings and the RFC 8484 messages exist and are tested, and switching the setting
  on logs a warning. PROGRESS.md has the plan.
- **`TMPDIR` is set in Kotlin** before the native library loads, because Rust's default is
  not writable for Android apps.
- **Logs.** Servo logs at `warn` and above, so that addresses do not end up in logcat.
