# Production review

26 December 2026, version 0.6.0. What was asked for: YouTube without ads and with working buttons,
an interface and icon of the first rank, the download crash, honest tests, and a build that is ready
for release.

**In short:** everything on the list is built, and all checks are green in [run 60](https://github.com/Dev-hari1433/rust-browser/actions/runs/51946360630). Of the 67 tests
of the finished APK, 66 pass. The last one, a YouTube video with sound, could not be tried, because YouTube
asks the test machines to prove that they are a person. The download crash was never seen on a test machine,
so its fix is the likely one and not a proven one. What only a phone can show is listed at the end.

## A. YouTube

### Buttons and video

| Button | What was missing | Now |
|---|---|---|
| Full screen | The bars of Android stayed, the phone did not turn, the screen could go dark | Both sorts of bars go, the phone turns the way the video is made, the screen stays on. Back leaves full screen first |
| Play and pause outside the app | There was no media session | Notification, lock screen, headphones and car. "Play videos in the background" is under Settings > Videos |
| Home button during a full-screen video | The video disappeared | It goes on in a small window |
| Share | Already went to Android's share sheet | Unchanged, and tested |
| Quality, speed, captions, comments, save, menu | They run in YouTube's own page | Nothing that they load is blocked: `s.ytimg.com`, the player, `youtubei/v1/next` and `browse` have a test of their own against all lists and both strengths |

### Ads, in three layers

1. **Requests.** Nine lists, eight of them already in the app, are updated: EasyList, EasyPrivacy, uBlock Origin's
   and others. Two strengths. A request waits 50 ms at most; an answer that comes later still stops
   what had to be stopped, because what the server sends waits up to a second for it.
2. **Answers.** YouTube sends its ads inside the answer that describes the video. A script that runs
   before YouTube's own takes `adPlacements`, `playerAds`, `adSlots` and `adBreakHeartbeatParams`
   out of it. An ad that gets through is muted and passed, and the complaint about ad blockers goes.
3. **Looks.** Empty places are hidden. Settings > Videos also hides Shorts, promoted videos, and
   members-only videos and Playables.

The Shields panel names what was blocked on the page, and the start page counts everything. Requests
are counted exactly. Data and time saved are estimates from that number, and are labelled so.

**What this proves, and what not.** On the real youtube.com, a test script gave the page a made-up answer with four fields,
three of them for ads. Only the one about the video was left, and with the shield down all four were there.
Real ads were not seen there. YouTube asks GitHub's machines to prove that they
are a person and plays nothing there, so **a whole video without ads can only be seen on a phone.** YouTube changes its pages often and on purpose, so no
blocker can promise that this lasts.

## B. Interface and icon

- **Icon:** a shield in two layers around an arrow, from `#FF5722` to `#FF8A00` on `#0F111A` to
  `#1C1F33`. A drawing of our own, with a one-colour version for themed icons. Orange is also Brave's
  colour. The shape is different; to be further away, indigo to pink is a change of two values.
- **Start:** the start screen has the theme that was chosen, also before the app runs, so nothing
  flashes white. The engine starts with the process and not with the first page.
- **Bars** move with the finger without changing the size of the page. Pulling down at the top
  reloads, swiping the address bar changes tabs, swiping from an edge turns the page.
- **Shields** have a panel of their own: one large switch, the list of what was blocked, strength,
  HTTPS, scripts, fingerprinting and cookie notices, kept for each site.
- **Start page** with statistics, search engines, sites and a picture of one's own; a violet one for
  private tabs. **Tabs** as pictures or as a list, with undo. **Menu** with the most used things in
  one row.
- Dark is the usual theme; light, black, like the phone, and colours of the wallpaper are choices.

The public guidelines of the skills impeccable, taste-skill and hallmark were used for reading, as
the skills themselves are not installed here, together with the installed one for frontend design.

## C. The download crash

**Status: the likely cause is fixed, but the crash itself was never seen on a test machine.** It
follows from the code and from Android's rules. There was no crash trace to compare it with.

1. **The likely cause.** Android ends an app that promises a foreground service and then stops it
   before keeping the promise (`ForegroundServiceDidNotStartInTimeException`). `DownloadService`
   stopped itself with `stopSelf()`, which also ends starts that are still on their way. Pausing one
   file while another begins, or a small file that is done at once, meets exactly that moment. Now it
   shows its notification first in every case, and stops with the number of the latest start only
   (`ForegroundWork`, shared with the video controls).
2. **Pause and continue in quick succession.** News of the attempt before arrived after the new one had
   begun, and could end or spoil it. Every attempt has a number now, and late news is ignored. The new
   Rust test for this fails without the fix.
3. **Files that began in a page.** Without a body from the engine, a download failed. Rust now asks for
   the file itself. A stream that was given up no longer writes into its file.
4. **The question about notifications** came again whenever downloads became active, and covered the
   screen. It is asked once.

The new stress tests were also run against the app from before. They did not make it crash either, which
is why the cause is called likely. If it happens again, Settings > Crash reports has the trace that is
needed.

## D. Were the tests honest?

Every change to a test since the first milestone was read again.

| Found | Now |
|---|---|
| The YouTube test passed when YouTube asked for proof of a person, or refused the machine | It is reported as skipped, with a warning "NOT PROVEN" on the run |
| The YouTube page was not part of the test without a network | It must fail with "You are offline" in airplane mode, like the five other sites |
| A crash of the browser between two tests could go unnoticed | Any crash of the main process fails the run, since run 48 |
| Forms were typed with hardware keys, which changed places on slow emulators | They are typed on the keyboard on the screen. The fault with hardware keys remains, see PROGRESS.md |
| Real sites get a second try | Stays, because other people's sites fail too. Every retry is in the log |

Every test that loads a real site checks the status, the host, the encryption, a text that only this
site has, and that the picture is not blank. The same check fails for all of them in airplane mode.

New: downloads under rapid pause, continue and cancel with five files at once; 25 small files in a row;
video controls, full screen and the small window; Shields for one site; the counters; bars that make
room; ads in YouTube's answers; YouTube in airplane mode. That makes 67 tests of the finished APK.

## E. Scorecard

Built from commit `edefb61` in [run 60](https://github.com/Dev-hari1433/rust-browser/actions/runs/51946360630).

| | Result |
|---|---|
| Rust | 344 tests pass, none fail |
| App | Unit tests and lint pass |
| Minified ARM64 APK on Android 14 | 66 of 67 tests pass, one not proven (YouTube with sound), none fail |
| Crashes of the browser during the tests | None. The tests crash a page on purpose |
| `rust-browser-arm64-v8a.apk` | 105,017,056 bytes |
| `rust-browser.aab` | 119,064,956 bytes |
| Pages of 16 KB | All 18 ARM64 libraries, in the APK and in the AAB |
| Signature | Debug key |

SHA-256:

```
376da92ddc60e60035ad683f8e37aa45635dd0549e878b132ebf59e7e1e93e4e  rust-browser-arm64-v8a.apk
a01e79266853bcc9dfd76a493c019cdffec7db0277853a249db36408f6e19a2e  rust-browser.aab
```

GitHub keeps the debug key in a cache, so builds of one branch share it, but other branches have another one
and it is lost when the cache is. Android then asks to uninstall the older version first, which deletes its
bookmarks and settings. A release key of one's own ends this.

What the check of the APK printed (the AAB gives the same for each library):

```
libEGL_angle.so: AArch64, made for pages of 16 KB
libGLESv2_angle.so: AArch64, made for pages of 16 KB
libandroidx.graphics.path.so: AArch64, made for pages of 16 KB
libbrowser_ffi.so: AArch64, made for pages of 16 KB
libclearkey.so: AArch64, made for pages of 16 KB
libcrashhelper.so: AArch64, made for pages of 16 KB
libcrashtools.so: AArch64, made for pages of 16 KB
libfreebl3.so: AArch64, made for pages of 16 KB
libgkcodecs.so: AArch64, made for pages of 16 KB
libjnidispatch.so: AArch64, made for pages of 16 KB
liblgpllibs.so: AArch64, made for pages of 16 KB
libmozavcodec.so: AArch64, made for pages of 16 KB
libmozavutil.so: AArch64, made for pages of 16 KB
libmozglue.so: AArch64, made for pages of 16 KB
libnss3.so: AArch64, made for pages of 16 KB
libplugin-container.so: AArch64, made for pages of 16 KB
libsoftokn3.so: AArch64, made for pages of 16 KB
libxul.so: AArch64, made for pages of 16 KB
```

## Not proven here

- Anything on a real phone: smoothness, battery, sound, and YouTube without ads. The spec asks for at
  most 5 % janky frames; an emulator without a graphics card cannot measure that.
- **Two crashes of the engine** in one of the full trials: both within ten seconds on the same Android 14
  test machine, both in memory that Gecko's own JavaScript compiler had just written. Android 14
  runs the ARM64 file by translation there, which is the suspect. The same tests passed when they were
  repeated. A phone does not translate, but only phones can prove that this never happens on them.
- Signing with the real key, because there is none in the repository's secrets yet (RELEASE.md).
