#!/usr/bin/env bash
# Devices with memory pages of 16 KB can only load libraries that are laid out for it,
# both within the library and within the APK. Usage: check-alignment.sh <APK>
set -euo pipefail

apk=$1
work=$(mktemp -d)
unzip -q "$apk" 'lib/*' -d "$work"
libraries=$(find "$work" -name '*.so' | sort)
[ -n "$libraries" ] || { echo "::error::There are no native libraries in $apk"; exit 1; }
for library in $libraries; do
  segments=$(readelf -lW "$library" | awk '$1 == "LOAD" { print $NF }')
  [ -n "$segments" ] || { echo "::error::Cannot read $library"; exit 1; }
  for alignment in $segments; do
    if ((alignment < 16384)); then
      echo "::error::${library#"$work/"} does not support pages of 16 KB, its alignment is $alignment"
      exit 1
    fi
  done
  echo "${library#"$work/"}: $(readelf -hW "$library" | awk -F: '/Machine/ { gsub(/^ +/, "", $2); print $2 }'), made for pages of 16 KB"
done
tools=$(find "$ANDROID_HOME/build-tools" -mindepth 1 -maxdepth 1 | sort -V | tail -n 1)
"$tools/zipalign" -c -P 16 4 "$apk"
echo "zipalign: aligned"
