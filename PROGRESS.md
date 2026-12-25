# Progress

## Phase 1

- [x] `browser-core`: tab state machine, history, sessions, configuration, event bus
- [x] `browser-net`: policy engine, DNS-over-HTTPS messages, cache rules
- [x] `browser-engine`: Servo behind `RenderBackend`, request interception, vsync, surfaces
- [x] `browser-ffi`: UniFFI API, JNI surface handoff, panic containment
- [x] `android/`: address bar, progress, back, forward, reload, stop, touch, keyboard, links
      from other apps
- [x] Emulator tests on Android 8 and 14 for every push: address bar, back, forward, reload,
      scrolling, tapping, typing, going to the background, links from other apps, text in
      Indian and other non-Latin scripts, and real sites over HTTPS
- [ ] Try it on real phones. So far it has only run on emulators, which draw in software, so
      nothing is known yet about speed, battery use or graphics drivers

## Phase 2

- [x] `browser-net`: DNS over HTTPS enforced by a local `CONNECT` proxy, which also stops DNS
      rebinding; ad and tracker blocker with list updates; resumable downloads; certificate
      details
- [x] `browser-storage`: bookmarks with folders and tags, history with full-text search,
      choices per site, a private overlay that is never written to disk
- [x] `browser-core`: hibernation of tabs, private tabs, undo, download state, checks for links
      to other apps
- [x] `browser-reader`: finds the article of a page and renders it
- [x] `browser-engine`: dialogs, `<select>`, file picker, permissions, context menu, find in
      page, zoom, desktop site, private storage, certificate errors, accessibility tree,
      frame times
- [x] `browser-ffi`: all of it for Kotlin, and a performance line in logcat
- [x] `android/`: tab switcher, private tabs, address bar with suggestions at the top or bottom,
      dialogs, reader, library and settings screens. Tests drive the app on emulators with
      Android 8 and 14: ad blocking, tabs, private tabs, history, bookmarks, dialogs,
      `<select>`, settings, find, reader, downloads, permissions, other apps, screen readers
- [ ] Try it on real phones, and measure frame times at 60 and 120 Hz. README.md says how

## Phase 3

- [x] `browser-net`: tracking parameters, suggestions, a log of requests, pages as one file,
      a diagnostic server for this device only
- [x] `browser-storage`: speed dial, saved pages, counters, user scripts and styles
- [x] `browser-core`: seven search engines and your own, the start page, crash reports without
      addresses, a start that survives crash loops
- [x] `browser-ext`: user scripts, styles for a site, dark colours for bright pages
- [x] `browser-engine` and `browser-ffi`: all of it for Kotlin, clearing chosen data, burn
- [x] `android/`: start page and private start page, a toolbar and menu where every control
      works, Back, sharing from and to other apps, saved pages, diagnostics, icon, splash
      screen. Every button has a test on emulators with Android 8, 14 and 16
- [x] Release: optimised and minified APK and AAB, signing from outside the repository, checks
      for 16 KB pages, a smoke test of the minified app, a workflow for tags
- [ ] Everything in [RELEASE_CHECKLIST.md](RELEASE_CHECKLIST.md) that needs a real phone, a key
      or a Google Play account

## Known limits

Limits of Servo 0.9.0 that the embedder cannot fix:

- No sound or video on Android; media elements do nothing. Holding a link to a film offers other
  apps. Requests for the camera and microphone are refused with a message, because Servo has
  nothing on Android to record with.
- Certificates installed by the user or an administrator are ignored. Only the public web
  authorities count.
- `navigator.globalPrivacyControl` is set, but the `Sec-GPC` header is not sent.
- A restored or hibernated tab reopens its last page, without its back list.
- The progress bar is an estimate: Servo reports stages, not bytes.
- Servo is young. Expect some sites to look or work wrong.
  Wikipedia shows some of its icons as black squares, for example.
- Search engines decide what they send to a browser they do not know. Google sends a simpler
  page, on which no AI summary was seen. In the emulator tests, Ecosia asked for proof of not
  being a robot and Startpage was still checking. Not yet tried from a home connection.

Limits of the app:

- All tabs share one process, because Servo can only run once in each.
- A crash of the engine means restarting the app.
- User scripts have no `GM_*` functions.
- Colour and date pickers do not open.
- The screen reader support covers text, headings, links, buttons and form fields, not
  tables or live regions.
