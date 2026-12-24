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

## Known limits

Limits of Servo 0.9.0 that the embedder cannot fix:

- No sound or video on Android; media elements do nothing.
- Certificates installed by the user or an administrator are ignored. Only the public web
  authorities count.
- `navigator.globalPrivacyControl` is set, but the `Sec-GPC` header is not sent.
- A restored tab reopens its last page, without its back list.
- The progress bar is an estimate: Servo reports stages, not bytes.
- Servo is young. Expect some sites to look or work wrong.

Not built yet (requests for these are declined, so pages do not hang):

- `<select>` menus, file and colour pickers, `alert`/`confirm`/`prompt`, context menus
- permission prompts, downloads, `tel:`, `mailto:` and `intent:` links

## Phase 2

- [ ] **Enforce DNS over HTTPS.** Run a `CONNECT` proxy inside the process that resolves
      names with `browser-net::doh`, and point Servo's proxy preferences at it. It also lets
      `PrivateNetworkGuard` see resolved addresses, which stops DNS rebinding.
- [ ] **Ad and tracker blocking.** A `RequestPolicy` on top of filter lists (`adblock`
      crate), with updates, cosmetic filters through `UserContentManager`, and a per-site
      switch.
- [ ] Dialogs, menus, pickers and permission prompts in Compose
- [ ] Tab switcher; the session manager already handles many tabs
- [ ] Private tabs, with storage that is never written to disk
- [ ] Settings screen for what is in `config.json`
- [ ] Bookmarks, history screen, address suggestions
- [ ] Downloads and links to other apps
- [ ] Find in page, page zoom, desktop site
- [ ] Accessibility: expose the page to TalkBack
- [ ] Certificate details and an explicit way past certificate errors
- [ ] Release build: signing, size, start-up time, crash reports that ask first
- [ ] Measure frame times on real phones at 60 and 120 Hz
