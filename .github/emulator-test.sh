#!/usr/bin/env bash
# Runs the instrumented tests of a prebuilt APK on the connected emulator, as often as
# the first argument says. Every round starts like a new installation.
set -euo pipefail

app=dev.rustbrowser
rounds=${1:-1}
mkdir -p results
# Old Android versions sometimes refuse these, which does no harm.
adb logcat -G 16M || true
adb logcat -c || true
# Which kind of emoji a version has decides how they are drawn.
adb shell 'ls -l /system/fonts | grep -i emoji; grep -i -B 2 -A 2 emoji /etc/fonts.xml' || true
adb install -r "$(find apk -name app-debug.apk)"
adb install -r "$(find apk -name app-debug-androidTest.apk)"

failed=0
for ((round = 1; round <= rounds; round++)); do
  echo "Round $round of $rounds"
  adb shell pm clear "$app"
  # `am instrument` exits with 0 even when tests fail, so read its report.
  adb shell am instrument -w "$app.test/androidx.test.runner.AndroidJUnitRunner" | tee "results/tests-$round.txt"
  grep -q '^OK (' "results/tests-$round.txt" || failed=1
  # Pictures of failures have names of their own, so later rounds do not replace them.
  adb pull "/sdcard/Android/data/$app/files/screenshots" results/ || true
done

adb logcat -d > results/logcat.txt
if ((failed)); then
  # What the process was doing if it crashed. Older versions only log a part of it.
  adb root && adb wait-for-device && adb shell 'cat /data/tombstones/tombstone_* | grep -v "^memory" | head -n 400' || true
fi
echo "The minified app"
python3 .github/smoke-test.py "$(find apk -name 'app-phone-x86_64.apk')" 2>&1 | tee results/smoke.txt || failed=1
grep -E 'RustBrowser|libc  |DEBUG  |AndroidRuntime' results/logcat.txt | tail -n 200 || true
exit "$failed"
