#!/bin/sh
# Packs the macOS app into the directory named by the second argument: a disk
# image that holds the app beside a link to the Applications folder. The first
# argument is the version. Needs cargo-about.
set -eu

[ $# -eq 2 ] || { echo "usage: $0 <version> <output directory>" >&2; exit 2; }
image=monitor-automation-$1-macos-arm64.dmg
mkdir -p "$2"
out=$(cd "$2" && pwd)
cd "$(dirname "$0")/.."

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
sh release/third-party-notices.sh aarch64-apple-darwin "$work/THIRD-PARTY-NOTICES.txt"
sh release/macos-app.sh "$work/image" "$work/THIRD-PARTY-NOTICES.txt"
ln -s /Applications "$work/image/Applications"
hdiutil create -quiet -ov -format UDZO -fs HFS+ -volname "Monitor Automation" \
    -srcfolder "$work/image" "$out/$image"
