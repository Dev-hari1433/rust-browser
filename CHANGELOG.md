# Changelog

What is new for people who use the browser. Versions follow [Semantic Versioning](https://semver.org).

## Unreleased

### Added
- Bottom bar with Home, Bookmarks, Search, Tabs and Menu, and a button of your choice next to the
  address.
- A menu whose entries you can move and hide, "Shred site data", recent tabs, and links copied without tracking.
- Start page with drawn landscapes, and favorites or the sites you visit most.
- Settings in groups, with a search.
- Tab groups with names and colors.
- Downloads by kind and day, with search, speed, rename and delete, and a folder of your choice.
- The small video window also opens for videos that play in a page, not only for those in full
  screen, and has buttons to skip 10 seconds.
- A lock for private tabs.
- Scripts and stand-ins that filter lists ask for, rules that look at texts, and two more lists:
  against boxes over pages, and against bars that ask you to open an app.
- Android asks once whether videos and downloads may show their controls in the notification bar.
- Notifications for downloads: how far they are, with Pause and Cancel, and when they are done.

### Changed
- Ads cannot open windows or ask to open another app any more, not even after a tap. A site whose
  shield is down can.
- Reader mode is only offered at the bottom of a page if you switch that on. It is in the menu.

### Fixed
- Letters typed fast on a real keyboard keep their order in pages.
- Hidden bars leave no strip at the lower edge, and the keyboard no longer covers fields in sheets.
- The black theme is black in private tabs as well.
- YouTube holds videos back whose ads are blocked. Its mobile page now asks for them without ads.
- Requests of pages no longer pass the blocker twice, and the parts of a YouTube video do not wait for it.

## [0.6.0] - 2026-12-26

The first public preview.

### Added
- Pages by GeckoView 162, the engine of Firefox, with a Rust core around it.
- Ad and tracker blocker with nine lists, two strengths and a Shields panel for each site.
- Blocking of ads inside YouTube's answers, and switches that hide Shorts, promoted videos,
  members-only videos and Playables.
- Full screen, background play, picture-in-picture and media controls.
- Bars that hide while scrolling, an address bar at the top or bottom, tab previews, and a start
  page with statistics, search engines, sites and your own picture.
- Private tabs, HTTPS first, link cleaning, fingerprinting protection, encrypted DNS.
- Bookmarks, history, resumable downloads, offline pages, reader mode, find in page, zoom, desktop
  sites, dark websites, own scripts and styles.
- Error pages with technical details, and crash reports that stay on the phone.

### Fixed
- The likely cause of a rare crash during downloads: a foreground service that stopped too early.

[0.6.0]: https://github.com/Dev-hari1433/rust-browser/releases/tag/v0.6.0
