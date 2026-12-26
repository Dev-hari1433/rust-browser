# Polish of the interface

26 December 2026, on top of version 0.6.0. What was asked for: an interface as easy and fast as that of
the best Android browsers, under our own brand, and nothing that worked may break.

**In short:** everything on the list is built. The last run of the 87 tests on the finished APK is still going,
and its results and checksum follow here.

## Before and after

| | 0.6.0 | Now | Test |
|---|---|---|---|
| Lower bar | Back, Forward, own shortcut, Tabs, Menu | Home, Bookmarks, Search, Tabs, Menu. Holding Tabs opens, closes and makes private tabs. Back and Forward can be added, and the bar can be turned off | `BarsTest`, `SettingsTest.theBarsFollowTheSettings` |
| Address bar | Address and shield | Lock or warning, address with the site in bold, shield with a counter, a button of one's choice, a progress line | `BarsTest`, `PagesTest` |
| Typing an address | Suggestions, copy, share, paste and go | Also copy without tracking, scan a code, speak, and another search engine for one search | `BarsTest.linksAreCopiedWithoutTracking` |
| Menu | Two columns | A row of icons, then a list in groups, whose entries can be moved and hidden | `BarsTest.theMenuIsMadeToMeasure` |
| Start page | Statistics, sites, own picture | Six landscapes drawn by code, statistics, favorites or frequent sites on pages, each with a menu, and a sheet to change all of it | `BarsTest.theStartPageIsMadeToMeasure` |
| Settings | One long list | Fourteen screens and a search that leads to the setting | `SettingsTest.everyGroupOpensAndTheSearchLeadsThere` |
| Tabs | Pictures or a list, with undo | Also groups with names and colors, made by dragging or from a menu, a strip of the group under the page, and closed tabs that come back | `TabsTest.tabsLiveInGroups` |
| Ads | Eight lists that come with the app, one rule for windows: only after a tap | Two more lists, against boxes over pages and "open our app" bars. The scripts, stand-ins and text rules that the lists ask for work too. A window or another app opens only if the tap was meant for it, and nobody is asked | `PagesTest.adsOpenNoWindowsAndAskNothing` |
| Notifications | Downloads had a plain one; playing in the background needed a permission nobody asked for | Downloads show how far they are and how fast, with Pause and Cancel, and a second one says when they are done. Android asks once, when the first video or download starts | `LibraryTest.downloads`, `LibraryTest.aDownloadGoesOnAfterTheAppHasEnded`, `VideoTest` |
| Downloads | A list | Kinds, search, days, speed, free space, rename, delete with or without the file, a folder and a name of one's choice | `LibraryTest.downloadsAreSortedFoundRenamedAndDeleted` |
| Shields | Switches for a site | Whose site it is always shows, and one tap resets it. "Shred site data" deletes what one site stored | `PrivacyTest.aSiteKeepsItsOwnShields` |
| Small video window | Only from full screen, play and pause | Also for a video that plays in its page, opens by itself on leaving the app, grows out of the video, skips 10 seconds, and survives another theme or letter size | `VideoTest.fullScreenTakesTheWholePhone`, `VideoTest.aVideoInThePageBecomesASmallWindow` |
| Private tabs | Violet start page | Their colors in every sheet and dialog, and a lock with the screen lock of the phone | `SettingsTest.privateTabsCanBeLocked` |

Name, icon, landscapes and colors are our own. Nothing was taken from Brave: no name, logo, picture or code.

## Speed

What was done:

- What Rust reports is handed over as finished objects, and Compose now knows that they do not change
  (`compose-stability.conf`). It leaves out everything that looks the same as before.
- The landscape of the start page is kept as a picture, instead of being painted for every frame.
- Files, the database and pictures are read away from the main thread. Site icons (64), tab
  pictures (32) and pictures of downloads (48) have a limit each, and the oldest go first.
- The engine starts with the process, not with the first page. The connection to the search engine is made when
  the address field opens, and that to a likely page while typing. Private tabs do neither.

Measured by `SpeedTest` on the same kind of emulator, once with the APK of 0.6.0 and once with this one:

| | 0.6.0, two runs | Now, two runs |
|---|---|---|
| Cold start, median of five | 1,715 and 1,405 ms | 1,070 and 1,686 ms |
| Bars moving with a page, half of the frames within | 450 and 350 ms | 200 and 400 ms |
| Opening the tabs, half of the frames within | 300 ms (one run) | 150 and 300 ms |
| Scrolling the settings, half of the frames within | 150 ms (one run) | 150 and 300 ms |

Three later runs of this version had cold starts of 1,297, 1,307 and 1,862 ms. GitHub gives every run another machine, and the same version differs from run to run by more than the
two versions do. **So these numbers show no loss, and prove no gain either.**

Loading many parts of a page did get faster. Each of them asks the blocker, and that way is shorter now.
A page with 200 parts, three times in each run:

| | Before that change, one run | After it, three runs |
|---|---|---|
| All 200 parts | 2.5 to 3.8 s | 1.7 to 2.5 s |
| One part, median | 37 to 101 ms | 15 to 31 ms |

**Not proven: 5 % dropped frames at most.** GitHub's emulators draw without a graphics card, and there
even 0.6.0 drops nearly every frame. The numbers only compare the two versions. Smoothness has to be judged on a phone.

## Faults found and fixed

| Fault | Cause and fix |
|---|---|
| Letters typed fast on a real keyboard changed places | Gecko puts a letter where it believes the cursor to be, and learns that late. A letter now waits until the page has confirmed the one before, for a second at most, and not at all on pages that never answer (`TypedKeys`). `PagesTest.aRealKeyboardTypesInOrder` types 126 letters at once |
| A strip of the hidden bar stayed above Android's gesture line | Found by the tests of stage 1. The bars are cut off where Android's begin |
| Videos on YouTube start after up to 20 seconds | YouTube's servers hold a video back for as long as the ad would have run that a blocker removed. The app now asks for the video in a way that carries no such wait. The first video after opening YouTube may still wait. Only a phone can show how well this works |
| The keyboard could cover fields in a sheet | Sheets move above it |
| Black theme: private tabs and the start page were not black | They are. A landscape shows there only if one was chosen |
| With a real keyboard connected, Back did not leave the address field | Android's small keyboard bar took every step back. The app now hears of it first |
| Right after the first start, a slow phone showed a page before the scripts against ads were ready | The page waited 0.3 seconds for them, and now up to 2, together with the check of its address |
| Going back to a page let it ask to open another app | A tap now only counts for the page it was on |
| Entries of the menu could only be hidden with the small switch | The whole row takes the tap |

## Checks

Results follow when the last run ends.

## What only a phone can show

- [ ] Scrolling and moving bars feel smooth, and how much battery is used
- [ ] YouTube with sound and without ads. It asks GitHub's machines to prove that they are a person
- [ ] Unlocking private tabs with a fingerprint or face. The test uses a PIN
- [ ] Scanning a code with the camera, and speaking a search
- [ ] The small video window on phones whose makers change it, such as Samsung and Xiaomi
- [ ] A real keyboard by Bluetooth or cable. The test sends the same keys, without the device
