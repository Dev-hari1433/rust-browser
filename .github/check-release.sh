#!/usr/bin/env bash
# Checks the files of a release and collects them, with a report about their size.
# Usage: check-release.sh <Gradle's outputs directory> <directory for the results>
set -euo pipefail

outputs=$1
results=$2
work=$(mktemp -d)
mkdir -p "$results"
apk=$(find "$outputs/apk/release" -name '*.apk')
aab=$(find "$outputs/bundle/release" -name '*.aab')
cp "$apk" "$aab" "$results/"
cp "$outputs/mapping/release/mapping.txt" "$results/"

# Devices with memory pages of 16 KB can only load libraries that are laid out for it,
# both within the library and within the APK.
unzip -q "$apk" -d "$work/apk"
for library in "$work"/apk/lib/*/*.so; do
  name=${library#"$work/apk/"}
  for alignment in $(readelf -lW "$library" | awk '$1 == "LOAD" { print $NF }'); do
    if ((alignment < 16384)); then
      echo "::error::$name does not support pages of 16 KB, its alignment is $alignment"
      exit 1
    fi
  done
  echo "$name: made for pages of 16 KB"
done
tools=$(find "$ANDROID_HOME/build-tools" -mindepth 1 -maxdepth 1 | sort -V | tail -n 1)
"$tools/zipalign" -c -P 16 4 "$apk"
echo "zipalign: aligned"

# The names that native code and reflection look for must have survived R8.
for name in dev.rustbrowser.engine.NativeSurface dev.rustbrowser.ffi.UniffiLib com.sun.jna.Native; do
  grep -q "^$name -> $name:" "$results/mapping.txt" || { echo "::error::R8 renamed or removed $name"; exit 1; }
done

megabytes() { awk -v bytes="$1" 'BEGIN { printf "%.1f MB", bytes / 1048576 }'; }
{
  echo "| File | Size |"
  echo "|---|---|"
  for file in "$apk" "$aab"; do
    echo "| $(basename "$file") | $(megabytes "$(stat -c %s "$file")") |"
  done
  # Google Play sends each phone only what it can use, compressed.
  (cd "$work/apk" && zip -qr "$work/phone.zip" lib/arm64-v8a ./*.dex res resources.arsc assets 2> /dev/null) || true
  echo "| Download for a 64-bit ARM phone, about | $(megabytes "$(stat -c %s "$work/phone.zip")") |"
  echo
  echo "| Part of the APK | Unpacked | In the APK |"
  echo "|---|---|---|"
  unzip -v "$apk" | awk '
    NF == 8 && $1 ~ /^[0-9]+$/ {
      part = $8
      if (part ~ /^lib\//) { sub(/^lib\//, "", part) }
      else if (part ~ /\.dex$/) { part = "code (dex)" }
      else if (part ~ /^res\// || part == "resources.arsc") { part = "resources" }
      else { part = "other" }
      size[part] += $1; packed[part] += $3
    }
    END { for (part in size) printf "| %s | %.2f MB | %.2f MB |\n", part, size[part] / 1048576, packed[part] / 1048576 }
  ' | sort
} > "$results/sizes.md"
cat "$results/sizes.md"
[ -z "${GITHUB_STEP_SUMMARY:-}" ] || cat "$results/sizes.md" >> "$GITHUB_STEP_SUMMARY"
