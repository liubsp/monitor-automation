#!/bin/sh
# Installs, updates and uninstalls with the installer named by the first
# argument, silently and for the user who runs it. Meant for a machine without
# the app, such as a CI runner's; runs in Git's sh, which shows the registry
# under /proc.
set -eu

setup=$1
folder=$(cygpath "$LOCALAPPDATA")/Programs/"Monitor Automation"
shortcut=$(cygpath "$APPDATA")/Microsoft/Windows/"Start Menu"/Programs/"Monitor Automation.lnk"
entry=/proc/registry/HKEY_CURRENT_USER/Software/Microsoft/Windows/CurrentVersion/Uninstall/monitor-automation
# Keeps sh from taking /S for a path.
export MSYS_NO_PATHCONV=1

fail() {
    echo "$1" >&2
    exit 1
}

# The uninstaller goes on in a copy of itself, so that it can delete its file.
uninstall() {
    "$folder/uninstall.exe" /S
    tries=0
    while [ -e "$folder/monitor-automation-tray.exe" ] || [ -e "$entry" ]; do
        tries=$((tries + 1))
        [ "$tries" -le 30 ] || fail "the uninstaller doesn't finish"
        sleep 1
    done
}

[ ! -e "$folder" ] && [ ! -e "$entry" ] || fail "the app is installed on this machine"

other=$(mktemp -d)
echo theirs >"$other/LICENSE"
! "$setup" /S "/D=$(cygpath -w "$other")" || fail "the installer took a folder with another LICENSE"
[ "$(cat "$other/LICENSE")" = theirs ] || fail "the installer replaced a file that isn't the app's"
rm -r "$other"

"$setup" /S
for file in monitor-automation-tray.exe monitor-automation.exe LICENSE THIRD-PARTY-NOTICES.txt; do
    [ -s "$folder/$file" ] || fail "$file isn't installed"
done
[ -e "$shortcut" ] || fail "there is no Start menu entry"
[ -e "$entry/DisplayVersion" ] || fail "the app isn't among the installed ones"
"$folder/monitor-automation.exe" --help >/dev/null

"$folder/monitor-automation-tray.exe" &
tray=$!
sleep 5
kill -0 "$tray" || fail "the tray app doesn't stay open"
! "$setup" /S || fail "the installer replaced a running app"
kill "$tray"
wait "$tray" || true

echo old >"$folder/LICENSE"
"$setup" /S
cmp LICENSE "$folder/LICENSE" || fail "the update left an old file"

echo mine >"$folder/mine.txt"
uninstall
[ "$(ls "$folder")" = mine.txt ] || fail "the uninstaller left files, or deleted one that isn't the app's"
[ ! -e "$shortcut" ] || fail "the Start menu entry is still there"

# As someone who built the programs from source has them.
echo old >"$folder/monitor-automation-tray.exe"
echo old >"$folder/monitor-automation.exe"
"$setup" /S || fail "the installer refused a folder with the programs alone"
uninstall
[ "$(ls "$folder")" = mine.txt ] || fail "the uninstaller left files the second time"
[ "$(cat "$folder/mine.txt")" = mine ] || fail "installing again changed a file that isn't the app's"
rm -r "$folder"
echo "installed, updated and uninstalled"
