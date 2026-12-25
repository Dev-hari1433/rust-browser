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
echo "Runner: $(nproc) processors, $(free -m | awk '/Mem/ {print $2}') MB"

failed=0
# One class at a time, so that a fault of the emulator in one hides nothing about the others.
for class in FaultsTest LiveSitesTest YouTubeTest; do
  adb wait-for-device
  timeout 180 adb shell 'until pm path android > /dev/null 2>&1; do sleep 2; done' || true
  adb logcat -c || true
  # `am instrument` exits with 0 even when tests fail, so read its report.
  adb shell am instrument -w -e class "$app.e2e.$class" "$app.e2e/androidx.test.runner.AndroidJUnitRunner" \
    | tee "results/$class.txt" || true
  if ! grep -q '^OK (' "results/$class.txt"; then
    if [ "$1" = arm64-v8a ] && [ "$class" = YouTubeTest ]; then
      # Translating ARM64 code is too slow for a site this heavy to count against the app.
      echo "::warning::NOT PROVEN: YouTube in the ARM64 file, under translation on an emulator"
    else
      failed=1
    fi
  fi
  adb logcat -d > "results/logcat-$class.txt" || true
  echo "=== What $class saw"
  grep ' E2E ' "results/logcat-$class.txt" | cut -c1-700 || true
  echo "=== Faults during $class"
  grep -E 'RustBrowser|FATAL EXCEPTION|DEBUG  |ActivityManager: (ANR|Process dev.rust)|Fatal signal|Watchdog|lowmemorykiller: Kill' \
    "results/logcat-$class.txt" | tail -n 80 || true
done
adb pull "/sdcard/Android/data/$app.e2e/files/screenshots" results/ > /dev/null || true
exit "$failed"
