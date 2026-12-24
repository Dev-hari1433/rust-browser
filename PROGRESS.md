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
- [ ] A release signed with a key of your own, and crash reports that ask first

## Known limits

Limits of Servo 0.9.0 that the embedder cannot fix:

- No sound or video on Android; media elements do nothing. Sites can ask for the camera and
  microphone, but Servo has nothing on Android to record with, so they get no picture or
  sound even if you agree.
- Certificates installed by the user or an administrator are ignored. Only the public web
  authorities count.
- `navigator.globalPrivacyControl` is set, but the `Sec-GPC` header is not sent.
- A restored or hibernated tab reopens its last page, without its back list.
- The progress bar is an estimate: Servo reports stages, not bytes.
- Servo is young. Expect some sites to look or work wrong.

Limits of the app:

- All tabs share one process, because Servo can only run once in each.
- A crash of the engine means restarting the app.
- Colour and date pickers do not open.
- The screen reader support covers text, headings, links, buttons and form fields, not
  tables or live regions.
