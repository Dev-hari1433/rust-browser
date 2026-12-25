#!/usr/bin/env bash
# Starts both spike APKs. Android 14's Google image translates ARM64 code.
adb shell getprop ro.product.cpu.abilist
for abi in x86_64 arm64-v8a; do
  adb uninstall dev.rustbrowser > /dev/null || true
  adb logcat -c
  adb install --abi $abi /tmp/apk/spike-$abi.apk || continue
  adb shell am start -W -n dev.rustbrowser/.MainActivity
  for i in $(seq 60); do adb logcat -d -s Spike | grep -q 'stop success=true' && break; sleep 2; done
  sleep 5
  echo "=== $abi after $((i * 2)) s"; adb logcat -d -s Spike AndroidRuntime libc DEBUG | tail -n 60
  adb shell dumpsys package dev.rustbrowser | grep -i primaryCpuAbi
  adb exec-out screencap -p > /tmp/$abi.png
  convert /tmp/$abi.png -resize 300x -quality 50 jpg:- 2> /dev/null | base64 -w0 | sed "s/^/SHOT $abi /"; echo
done
