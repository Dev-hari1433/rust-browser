# Rust Browser

A privacy-first web browser for Android. Rust does the work, [Servo](https://servo.org)
0.9.0 renders the pages, and a small Jetpack Compose shell draws the controls.

- [ARCHITECTURE.md](ARCHITECTURE.md): threads, ownership across the FFI, surface lifecycle
- [PROGRESS.md](PROGRESS.md): what works, what does not yet, and the plan for Phase 2

## Layout

```
Cargo.toml                 Rust workspace
crates/
  browser-core/            tabs, history, sessions, configuration, event bus
  browser-net/             request policy, DNS-over-HTTPS messages, HTTP cache rules
  browser-engine/          RenderBackend trait and its Servo implementation
  browser-ffi/             the API Kotlin sees: UniFFI, plus one JNI function
  uniffi-bindgen/          generates the Kotlin bindings
third_party/servo-fonts/   Servo's font crate with a fix for Android, see its README
android/                   Gradle project, Kotlin and Compose
.github/workflows/         native builds, APK, emulator tests
```

## Get an APK without building

Every push to `main` builds a debug APK for `arm64-v8a` and `x86_64` devices. Open the
newest run of the **Android** workflow under *Actions*, download the `apk` artifact,
unzip it, and install it:

```sh
adb install -r app-debug.apk
```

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
   sdkmanager "platform-tools" "platforms;android-35" "build-tools;35.0.0" "ndk;28.2.13676358"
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

## Test

```sh
cargo test -p browser-core -p browser-net     # seconds, no Servo
cargo test --workspace                        # also renders pages with Servo; Linux
cargo clippy --workspace --all-targets -- -D warnings

cd android
./gradlew testDebugUnitTest                   # Kotlin, on the computer
./gradlew connectedDebugAndroidTest           # the whole app, on a device or emulator
```

The Servo tests draw in software and need EGL:
`sudo apt install libegl1 libgles2 libegl-mesa0 libgl1-mesa-dri libegl-dev`.
Unset `http_proxy` and similar variables for them, because they serve pages on localhost.

Logs: `adb logcat -s RustBrowser`.

## Settings

There is no settings screen yet. Settings are read at launch from
`files/browser/config.json` in the app's private storage; fields left out keep their
defaults. In a debug build:

```sh
echo '{"homepage": "https://example.com/", "blocked_hosts": ["doubleclick.net"]}' |
  adb shell "run-as dev.rustbrowser sh -c 'cat > files/browser/config.json'"
adb shell am force-stop dev.rustbrowser
```

`crates/browser-core/src/config.rs` lists every field.

## License

[MIT](LICENSE). Servo, including `third_party/servo-fonts`, is under the Mozilla Public License 2.0.
