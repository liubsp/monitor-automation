#!/bin/sh
# Builds "Monitor Automation.app" into the directory named by the first
# argument, replacing a bundle that is there. The bundle holds both programs, and
# the third-party notices if the second argument names them, as a copy that is
# passed on needs. It has an ad hoc signature, which is enough on this Mac; on
# others macOS asks before it opens the app, without a Developer ID signature
# and notarization.
set -eu

[ $# -eq 1 ] || [ $# -eq 2 ] || {
    echo "usage: $0 <output directory> [<third-party notices>]" >&2
    exit 2
}
mkdir -p "$1"
out=$(cd "$1" && pwd)
notices=${2:+$(cd "$(dirname "$2")" && pwd)/$(basename "$2")}
cd "$(dirname "$0")/.."

built=$(cargo build --release --locked --message-format=json-render-diagnostics |
    sed -n 's/.*"executable":"\([^"]*\)".*/\1/p')
version=$(cargo pkgid)
version=${version##*[#@]}

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
app="$work/Monitor Automation.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
for program in monitor-automation-tray monitor-automation; do
    cp "$(printf '%s\n' "$built" | grep "/$program\$")" "$app/Contents/MacOS/"
done
cp LICENSE "$app/Contents/Resources/"
[ -z "$notices" ] || cp "$notices" "$app/Contents/Resources/THIRD-PARTY-NOTICES.txt"
cargo run --release --quiet --locked --example macos_icon -- "$work/AppIcon.iconset"
iconutil --convert icns --output "$app/Contents/Resources/AppIcon.icns" "$work/AppIcon.iconset"

cat >"$app/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleDevelopmentRegion</key>
    <string>en</string>
    <key>CFBundleExecutable</key>
    <string>monitor-automation-tray</string>
    <key>CFBundleIconFile</key>
    <string>AppIcon</string>
    <key>CFBundleIdentifier</key>
    <string>io.github.liubsp.monitor-automation</string>
    <key>CFBundleInfoDictionaryVersion</key>
    <string>6.0</string>
    <key>CFBundleName</key>
    <string>Monitor Automation</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleShortVersionString</key>
    <string>$version</string>
    <key>CFBundleVersion</key>
    <string>$version</string>
    <key>LSMinimumSystemVersion</key>
    <string>13.0</string>
    <key>LSUIElement</key>
    <true/>
    <key>NSHighResolutionCapable</key>
    <true/>
</dict>
</plist>
EOF
plutil -lint -s "$app/Contents/Info.plist"

codesign --force --sign - --identifier io.github.liubsp.monitor-automation.cli \
    "$app/Contents/MacOS/monitor-automation"
codesign --force --sign - "$app"
codesign --verify --strict "$app"

# The old bundle goes only once the new one is whole beside it.
new="$out/.Monitor Automation.app.new"
rm -rf "$new"
cp -R "$app" "$new"
rm -rf "$out/Monitor Automation.app"
mv "$new" "$out/Monitor Automation.app"
echo "$out/Monitor Automation.app"
