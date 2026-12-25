# Release checklist

What stands between a green build and a public release. GitHub checks everything that a
machine can check. The boxes here need a person, a phone, a key or an account.

## 1. The build

- [ ] The **Android** workflow is green for the commit: Rust checks, both native libraries,
      the release files, and the emulator tests on Android 8, 14 and 16
- [ ] `versionCode` in `android/app/build.gradle.kts` is higher than in the last release, and
      `versionName` and the version in `Cargo.toml` are what you want to publish
- [ ] `release/sizes.md` in the `release` artifact holds no surprise; compare it with the
      table at the end

## 2. The key

Google Play signs what users install with a key of its own (Play App Signing). You sign what
you upload with an *upload key*. It proves that an update comes from you, so keep a copy
outside your computer. If it is lost, Google can replace it, which takes days.

- [ ] Create it once, outside this repository:

  ```sh
  keytool -genkeypair -v -keystore release.jks -alias upload -keyalg RSA -keysize 4096 -validity 10000
  ```

- [ ] For the **Release** workflow, add these under *Settings → Secrets and variables → Actions*:

  | Secret | Value |
  | --- | --- |
  | `RELEASE_KEYSTORE` | the output of `base64 -w0 release.jks` |
  | `RELEASE_STORE_PASSWORD` | password of the file |
  | `RELEASE_KEY_ALIAS` | `upload` |
  | `RELEASE_KEY_PASSWORD` | password of the key |

  Only that workflow reads them; tests and pull requests never see them. Without them it
  still runs, and its files stay unsigned.
- [ ] Push a tag such as `v0.3.0`. The workflow runs every check again and drafts a release on
      GitHub with the APK, the AAB, `mapping.txt` and the sizes
- [ ] Check the signature: `apksigner verify --print-certs app-release.apk`

## 3. On real phones

Emulators draw in software and have no real graphics driver, so nobody knows yet how the
browser behaves on a phone. Use at least two, with different graphics chips (Adreno, Mali),
and one with a 120 Hz display. The `phone-apk` artifact installs next to a release.

- [ ] It starts, the splash screen gives way to the start page, and the icon looks right
- [ ] Text, pictures and scrolling are fine on ten sites you use every day
- [ ] Flinging, pinching and pulling down to reload feel like in other browsers
- [ ] Each control in the toolbar and the menu does what it says, with the bar at the top and
      at the bottom; holding Back shows the history; swiping the bar changes tabs
- [ ] Typing with your usual keyboard, also with suggestions, swiping and another language
- [ ] Turning the phone, split screen, and the camera app and back: the page is still there
- [ ] A call comes in while a page loads; the phone is locked and unlocked
- [ ] Switching between Wi-Fi and mobile data, and flight mode: errors are clear, and
      *Reload* works afterwards
- [ ] A download of over 100 MB, with the app in the background
- [ ] A link from another app opens here; *Share* finds other apps; a film opens in a player
- [ ] As the default browser for a day
- [ ] TalkBack reads the toolbar and a page; the largest font size cuts nothing off
- [ ] Private tabs do not show in the overview of recent apps, and *Burn* leaves nothing behind
- [ ] An hour of use: no crash, the phone stays cool, the battery use is acceptable

### Speed

`about:perf` shows the figures; README.md says how to log them. These are goals, not results:

| | Goal | Limit |
| --- | --- | --- |
| Cold start to the first frame of a page | 1.5 s | 3 s |
| 95th percentile of frame time at 60 Hz | 12 ms | 16.7 ms |
| 95th percentile of frame time at 120 Hz | 7 ms | 8.3 ms |
| Memory with one simple page | 300 MB | 450 MB |
| Memory with ten tabs, most of them asleep | 600 MB | 900 MB |

Measure on the slowest phone that you want to support. Above a limit, do not publish.

- [ ] Measured on: ______ with: ______

### Phones with memory pages of 16 KB

GitHub checks how the libraries are laid out. Whether they also run needs such a device: a
Pixel 8 or later with *Developer options → Boot with 16 KB page size*, or the emulator image
"16 KB Page Size".

- [ ] It starts and opens a page there

## 4. Google Play

Rules change; the Play Console has the last word.

- [ ] **Account.** New personal accounts must test with real testers before they may publish
- [ ] **Upload** `app-release.aab` to internal testing first, together with `mapping.txt`, which
      makes crash reports readable
- [ ] **Target.** The app targets Android 16 (API 36), which new apps must do since August 2026
- [ ] **Privacy policy.** A public web page is required, because the app asks for the location.
      It can say what the next table says
- [ ] **Data safety.** There is no server, no advertising and no analytics. What leaves the
      phone, and to whom:

  | What | To whom | When |
  | --- | --- | --- |
  | Requests of the pages you open | the sites | always |
  | Search terms | the search engine you chose | when you search |
  | What you type in the address bar | the search engine you chose | only with suggestions on; never in private tabs |
  | Names of sites | the DNS provider in the settings | with private DNS on |
  | A download of the filter lists, without any identifier | easylist.to, secure.fanboy.co.nz | every few days |
  | Your location | a site | only after you agree, for each site |
  | Crash reports | whom you share them with | only when you share one |

- [ ] **Permissions to explain**

  | Permission | Why |
  | --- | --- |
  | `ACCESS_COARSE_LOCATION`, `ACCESS_FINE_LOCATION` | sites that ask for it, while the app is open. Not in the background |
  | `FOREGROUND_SERVICE_DATA_SYNC` | downloads go on when the app is in the background. Play asks for a short film of it |
  | `POST_NOTIFICATIONS` | progress of downloads |
  | `WRITE_EXTERNAL_STORAGE`, up to Android 9 | saves downloads |

- [ ] **Content rating.** A browser shows anything from the web: answer "yes" to unrestricted
      internet access
- [ ] **Licences.** The app contains Servo under the Mozilla Public License 2.0, with changes in
      `third_party/`. Say where the source of those files is. The filter lists have licences of
      their own: check them before you publish
- [ ] **Store entry**: name, description, icon with 512 pixels, pictures from a phone. Say
      honestly what does not work yet (next section)
- [ ] **Security updates.** A browser needs them. Decide who follows Servo's releases, and how
      fast a fix reaches users
- [ ] Release to 5 % of the users first, and look at *Android vitals* for a week

## 5. What Servo 0.9.0 cannot do

Tell users and testers, so that nobody reports it as a bug of the app:

- No sound or video. Holding a link to a film offers other apps; the menu can open the whole
  page in another app
- No camera, microphone or picture in picture. The app refuses such requests with a message
- No certificates that a user or employer installed
- No extensions from other browsers; user scripts have no `GM_*` functions
- A tab that slept or was restored loads again and has lost the pages before it
- Some sites look or work wrong. Banking and other sites with strict checks may refuse it
- All tabs share one process, so a page that crashes the engine ends the app; the next start
  brings the tabs back
- One browser engine per process, and no separation between sites as strong as in Chrome

## 6. Sizes

From the build of 25 December 2026 ([run 26](https://github.com/Dev-hari1433/rust-browser/actions/runs/51731246821)).
Every build prints this table for itself, in the step that checks the release.

| File | Size |
| --- | --- |
| Download from Play for a 64-bit ARM phone, about | 41.6 MB |
| `app-release.aab`, with both ABIs and the symbols for crash reports | 178.8 MB |
| `app-release-unsigned.apk`, with both ABIs | 213.6 MB |

What is in the APK:

| Part | Size | In the APK |
| --- | --- | --- |
| Engine for arm64-v8a (`libbrowser_ffi.so`) | 100.17 MB | 100.17 MB |
| Engine for x86_64 (`libbrowser_ffi.so`) | 109.12 MB | 109.12 MB |
| Other native libraries, both ABIs | 2.66 MB | 2.66 MB |
| Code (dex) | 2.89 MB | 1.33 MB |
| Resources | 0.24 MB | 0.24 MB |
| Other | 0.10 MB | 0.04 MB |

Native libraries are stored without compression, so that Android can load them straight from the
APK. Play compresses them for the download. Nearly all of the size is Servo.
