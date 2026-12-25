# Rust Browser

A privacy-first web browser for Android. Rust does the work, [Servo](https://servo.org)
0.9.0 renders the pages, and a small Jetpack Compose shell draws the controls.

- [ARCHITECTURE.md](ARCHITECTURE.md): threads, ownership across the FFI, surface lifecycle
- [PROGRESS.md](PROGRESS.md): what works, and what does not yet
- [RELEASE_CHECKLIST.md](RELEASE_CHECKLIST.md): from a green build to Google Play

## Layout

```
Cargo.toml                 Rust workspace
crates/
  browser-core/            tabs, sessions, hibernation, configuration, event bus
  browser-net/             request policy, ad blocker, DNS over HTTPS, local proxy, downloads
  browser-storage/         SQLite: bookmarks, history, saved pages, choices per site
  browser-reader/          finds the article of a page and renders it
  browser-ext/             user scripts, styles per site, dark colours
  browser-engine/          RenderBackend trait and its Servo implementation
  browser-ffi/             the API Kotlin sees: UniFFI, plus one JNI function
  uniffi-bindgen/          generates the Kotlin bindings
third_party/               Servo crates with small fixes
android/                   Gradle project, Kotlin and Compose
.github/                   native builds, release files, emulator tests
```

## Put it on a phone

**Without building.** Each run of the **Android** workflow under *Actions* has a `phone-apk`
artifact: 64-bit ARM, optimised, signed with a debug key. Download and unzip it.

**Or build it** (see below for the tools):

```sh
cd android
./gradlew :app:assemblePhone -PrustAbis=arm64-v8a
```

The result is `android/app/build/outputs/apk/phone/app-phone.apk`. Turn on *USB debugging* in
the phone's developer options, connect it, and install:

```sh
adb install -r android/app/build/outputs/apk/phone/app-phone.apk
adb shell am start -n dev.rustbrowser.phone/dev.rustbrowser.MainActivity
```

It is called `dev.rustbrowser.phone`, so it does not replace a debug build or a later
release. Two APKs from different computers have different debug keys; if Android refuses
the update, uninstall the old one first, which also deletes its data.

## Measure speed on a phone

*Settings → Speed and memory*, or `about:perf` in the address bar, shows live figures. The same figures go to the log every 30
seconds while something is drawn:

```sh
adb logcat -s RustBrowser | grep performance
```

- **Start**: from the start of the app to the first frame of a page. Close the app first with
  `adb shell am force-stop dev.rustbrowser.phone`.
- **Frames**: at 60 Hz a frame has 16.7 ms, at 120 Hz 8.3 ms. "Late" counts frames that came
  at least half a refresh too late. Scroll a long article for ten seconds and compare.
- **Memory**: compare with one tab and with many, before and after
  `adb shell am send-trim-memory dev.rustbrowser.phone RUNNING_CRITICAL`.

## Build it yourself

Use Linux (on Windows, WSL 2) with 16 GB of memory and 40 GB of free disk. The first
build compiles Servo and takes from half an hour to a few hours; later ones are quick.
Building on Windows itself or on macOS has not been tried.

1. Install the build tools, [rustup](https://rustup.rs) and JDK 17. On Ubuntu:

   ```sh
   sudo apt install build-essential clang libclang-dev cmake pkg-config python3 openjdk-17-jdk
   ```

2. Install Android's [command-line tools](https://developer.android.com/studio#command-line-tools-only),
   then the SDK packages:

   ```sh
   export ANDROID_HOME="$HOME/Android/Sdk"
   sdkmanager "platform-tools" "platforms;android-36" "build-tools;35.0.0" "ndk;28.2.13676358"
   ```

3. Install cargo-ndk. The Rust toolchain and Android targets in `rust-toolchain.toml`
   install themselves.

   ```sh
   cargo install cargo-ndk --version 4.1.2 --locked
   ```

4. With a device or emulator connected (`adb devices`), build, install and start:

   ```sh
   cd android
   ./gradlew installDebug
   adb shell am start -n dev.rustbrowser/.MainActivity
   ```

   The APK is `android/app/build/outputs/apk/debug/app-debug.apk`. Gradle runs cargo-ndk
   and generates the Kotlin bindings by itself. Building for one ABI takes half the time:

   ```sh
   ./gradlew installDebug -PrustAbis=arm64-v8a   # phones
   ./gradlew installDebug -PrustAbis=x86_64      # emulators on a PC
   ```

Emulators need Android 8 (API 26) or newer and OpenGL ES 3.

## Make a release

```sh
cd android
./gradlew assembleRelease bundleRelease
```

builds an APK and an AAB, minified and with both ABIs. Without a key they are unsigned. To
sign them, set these in `~/.gradle/gradle.properties` or in the environment, never in this
repository:

```properties
RELEASE_STORE_FILE=/home/you/keys/release.jks
RELEASE_STORE_PASSWORD=…
RELEASE_KEY_ALIAS=…
RELEASE_KEY_PASSWORD=…
```

On GitHub, the **Release** workflow does it for every tag that starts with `v`. See
[RELEASE_CHECKLIST.md](RELEASE_CHECKLIST.md) for the secrets it reads.

## Test

```sh
# Seconds, no Servo:
cargo test -p browser-core -p browser-net -p browser-storage -p browser-reader -p browser-ext
cargo test --workspace                        # also renders pages with Servo; Linux
cargo clippy --workspace --all-targets -- -D warnings

cd android
./gradlew testDebugUnitTest                   # Kotlin, on the computer
./gradlew connectedDebugAndroidTest           # the whole app, on a device or emulator
```

The Servo tests draw in software and need EGL and fontconfig:
`sudo apt install libegl1 libgles2 libegl-mesa0 libgl1-mesa-dri libegl-dev libfontconfig1-dev`.
Unset `http_proxy` and similar variables for them, because they serve pages on localhost.

Logs: `adb logcat -s RustBrowser`.

## Look inside

These work in the address bar, and need nothing but the app: `about:perf`, `about:adblock`,
`about:version`, `about:settings`. *Settings → Developer tools* also records the requests and
console messages of pages that are not private. With *Diagnostics for a computer* on, the same comes
as JSON on the phone's port 9333, at an address with a random word that the settings show:

```sh
adb forward tcp:9333 tcp:9333
curl http://127.0.0.1:9333/<random word>/diagnostics.json
```

## Settings

The settings screen changes `files/browser/config.json` in the app's private storage. One
field is only in the file: `blocked_hosts`, a list of hosts to block besides the filter
lists. In a debug build:

```sh
adb shell run-as dev.rustbrowser cat files/browser/config.json
```

`crates/browser-core/src/config.rs` lists every field.

## License

[MIT](LICENSE). Servo, including the copies in `third_party`, is under the Mozilla Public License 2.0.
