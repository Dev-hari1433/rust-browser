#!/usr/bin/env bash
# Runs the instrumented tests of a prebuilt APK on the connected emulator.
set -euo pipefail

app=dev.rustbrowser
mkdir -p results
# Old Android versions sometimes refuse these, which does no harm.
adb logcat -G 16M || true
adb logcat -c || true
adb install -r "$(find apk -name app-debug.apk)"
adb install -r "$(find apk -name app-debug-androidTest.apk)"

# `am instrument` exits with 0 even when tests fail, so read its report.
adb shell am instrument -w "$app.test/androidx.test.runner.AndroidJUnitRunner" | tee results/tests.txt

adb logcat -d > results/logcat.txt
adb pull "/sdcard/Android/data/$app/files/screenshots" results/ || true
grep -E 'RustBrowser|libc  |DEBUG  |AndroidRuntime' results/logcat.txt | tail -n 200 || true
grep -q '^OK (' results/tests.txt
mkdir -p results/screenshots
adb shell am force-stop $app
adb shell am start -n $app/.MainActivity
sleep 1; adb exec-out screencap -p > results/screenshots/early.png
sleep 12; adb exec-out screencap -p > results/screenshots/late.png
adb shell dumpsys SurfaceFlinger | grep -v "^ *$" | head -c 14000 > results/sf.txt
