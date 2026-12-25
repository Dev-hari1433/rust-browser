#!/usr/bin/env bash
# Tests the release APK of one processor type on the connected emulator, from outside.
# Usage: release-test.sh <ABI>
set -euo pipefail

app=dev.rustbrowser
apk=apk/rust-browser-$1.apk
mkdir -p results
# Only this file is tested, and it is the file that is handed out.
(cd apk && grep "$(basename "$apk")" sha256.txt | sha256sum -c)
adb logcat -G 16M || true
# Other apps of a slow emulator must not cover the browser with their problems.
adb shell settings put global hide_error_dialogs 1
adb shell settings put secure show_ime_with_hard_keyboard 0
# A new emulator is busy for a while.
sleep 30
echo "Processor types: $(adb shell getprop ro.product.cpu.abilist)"
adb install --abi "$1" "$apk"
adb install apk/e2e.apk
adb shell dumpsys package "$app" | grep primaryCpuAbi
adb logcat -c || true

failed=0
# `am instrument` exits with 0 even when tests fail, so read its report.
adb shell am instrument -w "$app.e2e/androidx.test.runner.AndroidJUnitRunner" | tee results/tests.txt
grep -q '^OK (' results/tests.txt || failed=1
adb logcat -d > results/logcat.txt
echo "=== What the tests saw"
grep ' E2E ' results/logcat.txt | cut -c1-700 || true
echo "=== Faults"
grep -E 'RustBrowser|AndroidRuntime|DEBUG  |ActivityManager: (ANR|Process dev.rust)|Fatal signal' results/logcat.txt | tail -n 150 || true
adb pull "/sdcard/Android/data/$app.e2e/files/screenshots" results/ > /dev/null || true
exit "$failed"
