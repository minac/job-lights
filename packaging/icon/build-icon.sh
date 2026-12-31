#!/bin/bash
# Rebuild packaging/AppIcon.icns and packaging/icon/icon-256.png from packaging/icon/icon.svg.
# To switch variant: cp icon-b.svg icon.svg, then run this script.
# Needs rsvg-convert (brew install librsvg); sips and iconutil ship with macOS.
set -euo pipefail
cd "$(dirname "$0")"

TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
SET="$TMP/AppIcon.iconset"
mkdir -p "$SET"

rsvg-convert -w 1024 -h 1024 icon.svg -o "$TMP/1024.png"

# The standard iconset sizes: each base size at 1x and 2x.
for s in 16 32 128 256 512; do
  sips -z $s $s "$TMP/1024.png" --out "$SET/icon_${s}x${s}.png" >/dev/null
  d=$((s * 2))
  sips -z $d $d "$TMP/1024.png" --out "$SET/icon_${s}x${s}@2x.png" >/dev/null
done

iconutil -c icns "$SET" -o ../AppIcon.icns
cp "$SET/icon_256x256.png" icon-256.png
echo "built packaging/AppIcon.icns and packaging/icon/icon-256.png"
