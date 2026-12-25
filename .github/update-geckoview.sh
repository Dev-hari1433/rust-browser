#!/usr/bin/env bash
# Writes the newest stable GeckoView into libs.versions.toml, and `new=<version>` into
# $GITHUB_OUTPUT if that is a change. Usage: update-geckoview.sh [maven-metadata.xml]
set -euo pipefail

file=android/gradle/libs.versions.toml
# "geckoview" is the stable channel. Beta and Nightly are published under other names.
source=https://maven.mozilla.org/maven2/org/mozilla/geckoview/geckoview-arm64-v8a/maven-metadata.xml
metadata=$([ $# -gt 0 ] && cat "$1" || curl -fsS --retry 3 "$source")
newest=$(grep -oE '<version>[0-9]+\.[0-9]+\.[0-9]{14}</version>' <<< "$metadata" | grep -oE '[0-9.]{10,}' | sort -V | tail -n 1)
current=$(sed -nE 's/^geckoview = "(.*)"/\1/p' "$file")
[ -n "$newest" ] && [ -n "$current" ]
echo "In use: $current. Newest: $newest"
if [ "$(printf '%s\n' "$current" "$newest" | sort -V | tail -n 1)" = "$current" ]; then exit; fi
sed -i -E "s/^geckoview = .*/geckoview = \"$newest\"/" "$file"
echo "new=$newest" >> "${GITHUB_OUTPUT:-/dev/stdout}"
