#!/usr/bin/env bash
# Devices with memory pages of 16 KB can only load libraries that are laid out for it,
# both within the library and within the APK. Usage: check-alignment.sh <APK or AAB>
set -euo pipefail

package=$1
work=$(mktemp -d)
# In a bundle, they are in base/lib.
unzip -q "$package" '*.so' -d "$work"
libraries=$(find "$work" -name '*.so' | sort)
[ -n "$libraries" ] || { echo "::error::There are no native libraries in $package"; exit 1; }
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
echo "$(wc -w <<< "$libraries") libraries, all of them fit"

if [[ $package == *.aab ]]; then
  # Google Play makes the APKs, the way the bundle says.
  python3 -I - "$package" <<'PYTHON'
import sys, zipfile

def fields(data):
    """The fields of a message in the format of Protocol Buffers."""
    found, at = {}, 0
    def number():
        nonlocal at
        value = shift = 0
        while True:
            byte = data[at]
            at += 1
            value |= (byte & 0x7F) << shift
            shift += 7
            if byte < 0x80:
                return value
    while at < len(data):
        key = number()
        kind = key & 7
        if kind == 0:
            found[key >> 3] = number()
        elif kind == 2:
            size = number()
            found[key >> 3] = data[at:at + size]
            at += size
        elif kind in (1, 5):
            at += 8 if kind == 1 else 4
        else:
            sys.exit(f"::error::Cannot read BundleConfig.pb, kind {kind}")
    return found

# BundleConfig.optimizations.uncompress_native_libraries { enabled = 1, alignment = 2 }
config = fields(zipfile.ZipFile(sys.argv[1]).read("BundleConfig.pb"))
native = fields(fields(config.get(2, b"")).get(2, b""))
if not native.get(1):
    print("bundle: Android unpacks the libraries, so their place in the APK does not matter")
elif native.get(2) == 2:
    print("bundle: PAGE_ALIGNMENT_16K")
else:
    sys.exit("::error::The bundle does not ask for an alignment of 16 KB")
PYTHON
else
  tools=$(find "$ANDROID_HOME/build-tools" -mindepth 1 -maxdepth 1 | sort -V | tail -n 1)
  "$tools/zipalign" -c -P 16 4 "$package"
  echo "zipalign: aligned"
fi
