#!/usr/bin/env bash
# Tests the release APK of one processor type on the connected emulator, from outside.
# Usage: CLASSES="PagesTest ..." release-test.sh <ABI>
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
echo "Runner: $(nproc) processors ($(grep -m1 "model name" /proc/cpuinfo | cut -d: -f2- || true)), $(free -m | awk '/Mem/ {print $2}') MB"

# Old Android versions let only root switch airplane mode.
if [ "$(adb shell getprop ro.build.version.sdk | tr -d '\r')" -lt 30 ]; then
  # The connection can break at the first try.
  adb root || { sleep 5; timeout 60 adb wait-for-device; adb root; }
  timeout 60 adb wait-for-device
fi

failed=0
crashed=0
# One class at a time, so that a fault of the emulator in one hides nothing about the others.
for class in $CLASSES; do
  timeout 180 adb wait-for-device || true
  timeout 180 adb shell 'until pm path android > /dev/null 2>&1; do sleep 2; done' || true
  adb logcat -c || true
  # Written while the test runs, because a dead emulator cannot be asked any more.
  adb logcat > "results/logcat-$class.txt" 2> /dev/null &
  log=$!
  while sleep 15; do
    date -u +%T
    timeout 10 adb shell "grep -E 'MemAvail|SwapFree' /proc/meminfo; top -b -n 1 -m 5 -s 1 -o %CPU,RES,ARGS | tail -n 5; top -b -n 1 -H -m 5 -s 1 -o %CPU,PID,TID,CMD | tail -n 5" < /dev/null
  done > "results/load-$class.txt" 2>&1 &
  watch=$!
  # `am instrument` exits with 0 even when tests fail, so read its report.
  timeout 1800 adb shell am instrument -w -e class "$app.e2e.$class" \
    "$app.e2e/androidx.test.runner.AndroidJUnitRunner" | tee "results/$class.txt" || echo "$class did not end"
  kill "$watch" "$log" || true
  # Pages may crash, some on purpose. The browser itself must not, whatever the tests saw.
  if grep -qE 'F DEBUG +: Cmdline: dev\.rustbrowser$|Process: dev\.rustbrowser, PID' "results/logcat-$class.txt"; then
    echo "The browser itself crashed during $class"
    crashed=1
    failed=1
  fi
  if ! grep -q '^OK (' "results/$class.txt"; then
    failed=1
    echo "=== Load of the emulator during $class"
    tail -n 80 "results/load-$class.txt" | cut -c1-120
    echo "=== What the engine said"
    grep -E 'Gecko|GPU|EGL|SurfaceControl|BufferQueue|BLAST' "results/logcat-$class.txt" |
      grep -vE 'GeckoLibLoad|No listener for' | tail -n 80 | cut -c1-220 || true
    echo "=== What Android said when it died"
    tail -n 60 "results/logcat-$class.txt" | cut -c1-200
    grep -m1 -B60 -E 'DeadSystemException|FATAL EXCEPTION IN SYSTEM|WATCHDOG KILLING' "results/logcat-$class.txt" | cut -c1-220 || true
  fi
  # Skipped is not passed. `-r` would tell, but nobody could read the rest of the report.
  grep -o 'NOT PROVEN: .*' "results/logcat-$class.txt" | sort -u | while read -r line; do echo "::warning::$class: $line"; done || true
  echo "=== What $class saw"
  grep ' E2E ' "results/logcat-$class.txt" | cut -c1-700 || true
  echo "=== Faults during $class"
  grep -E 'RustBrowser|FATAL EXCEPTION|DEBUG  |ActivityManager: (ANR|Process dev.rust)|Fatal signal|WATCHDOG|lowmemorykiller: Kill' \
    "results/logcat-$class.txt" | tail -n 80 || true
  timeout 60 adb pull "/sdcard/Android/data/$app.e2e/files/screenshots" results/ > /dev/null || true
done
if [ "$crashed" = 1 ]; then
  # The log has no more than the address when ARM64 code is translated. This says whose it is.
  adb root || true
  timeout 60 adb wait-for-device || true
  for file in $(adb shell 'grep -lE "^Cmdline: dev.rustbrowser$" /data/tombstones/tombstone_?? 2> /dev/null' | tr -d '\r'); do
    echo "=== $file"
    adb shell cat "$file" | grep -v '^    0000' | grep -m1 -B12 -A12 -e '--->' | cut -c1-200 || true
    adb shell head -n 120 "$file" | cut -c1-200 || true
  done
fi
exit "$failed"
