# Progress

The plan and its gates are in [PRODUCTION_PLAN.md](PRODUCTION_PLAN.md). The first attempt, on
Servo, is in the history of `main` and in pull request 3.

All four milestones and the stage after them are built. The gates are decided on real phones only, and are still open.

## Built

- [x] **Milestone 1:** pages by GeckoView 162 in a minified ARM64 app, ready for 16 KB pages; error
      pages with technical details and "Copy error report"; the 15-second notice; a page, Rust or
      the engine can fail without taking the browser along
- [x] **Milestone 2:** seven search engines and own ones, start page with shortcuts, tabs that come
      back, private tabs, bookmarks, history, suggestions, questions and permissions of pages
- [x] **Milestone 3:** ad and tracker blocker, secure connections only, link cleaning, encrypted
      DNS, reader mode, find, zoom, desktop sites, downloads, saved pages, burning the session, dark
      websites, own scripts and styles
- [x] **Milestone 4:** `about:net` and the other pages for testing, crash reports, signed releases
      from a tag, a monthly proposal of the new engine

- [x] **Flagship stage:** new icon, start screen and interface with bars that make room; Shields per
      site; three layers against ads, also on YouTube; media controls, videos in the background and
      in a small window; the download fixes. See
      [PRODUCTION_REVIEW_REPORT.md](PRODUCTION_REVIEW_REPORT.md)
- [x] **Polish of the interface:** five buttons at the bottom, a menu to one's own measure, drawn
      landscapes on the start page, settings in groups with a search, tab groups, a downloads
      manager, and speed. See [UX_POLISH_REPORT.md](UX_POLISH_REPORT.md)

## Tested

83 tests use the finished release APK from outside, on an emulator with Android 14. It is the
ARM64 file for phones itself, run by translation. Releases and new versions of the engine are
also tested on Android 16. The results of every run are under
[Actions](https://github.com/Dev-hari1433/rust-browser/actions/workflows/android.yml).

## Not tested

- [ ] **Gates 1 to 4 on a phone.** An early version of Milestone 1 opened and searched on the owner's
      phone; nothing later has been tried there.
- YouTube with sound: the site loads, but asks GitHub's emulators for a robot check instead of
  playing. Sound and full screen are tested with a video of our own.
- Speed, smooth scrolling, battery, mobile data, and changing from Wi-Fi to mobile data.
- The Android 14 and 16 emulators show the colours of videos wrongly. Android 8 shows them right, so
  the emulators' own video decoder is suspected; a phone has to show it.
- Android 8 to 13. The app can be installed there, and was tested on Android 8 until
  26 December 2026.
- A single crash of the browser during a download, once on the Android 14 emulator. It did not come
  back in 54 more downloads, and its cause is unknown.
- Two crashes in the memory of Gecko's JavaScript compiler, on one Android 14 emulator on
  26 December 2026, not repeated since. The translation of ARM64 code is suspected.
- Signing with a real key, and Google Play. Without the key, APKs carry a debug key, and Android
  may ask to uninstall the old one first.
