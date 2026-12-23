#!/bin/sh
# Packs the built Windows programs into the directory named by the second
# argument: an installer, and an archive with the same files. The first argument
# is the version. Needs cargo-about, NSIS and 7-Zip.
set -eu

[ $# -eq 2 ] || { echo "usage: $0 <version> <output directory>" >&2; exit 2; }
version=$1
name=monitor-automation-$version-windows-x64
mkdir -p "$2"
out=$(cd "$2" && pwd)
cd "$(dirname "$0")/.."

files=target/package
rm -rf "$files"
mkdir -p "$files"
cp target/release/monitor-automation-tray.exe target/release/monitor-automation.exe LICENSE "$files/"
sh release/third-party-notices.sh x86_64-pc-windows-msvc "$files/THIRD-PARTY-NOTICES.txt"

rm -f "$out/$name.zip"
(cd "$files" && 7z a -tzip "$out/$name.zip" ./*)
makensis -V2 -WX -NOCD "-DVERSION=$version" "-DFILES=$files" "-DOUT=target/setup.exe" \
    release/windows-installer.nsi
mv target/setup.exe "$out/$name-setup.exe"
