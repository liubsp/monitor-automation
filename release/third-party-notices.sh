#!/bin/sh
# Writes the third-party notices for a release archive to the file named by
# the first argument: the licence texts of the packages the programs build in,
# followed by each package's NOTICE file, which Apache-2.0 requires to be
# passed on. Needs cargo-about.
set -eu

out=$1
here=$(dirname "$0")
crates=$(mktemp)
trap 'rm -f "$crates"' EXIT

manifest=$here/../Cargo.toml
cargo about generate --locked --fail -m "$manifest" -o "$out" "$here/notices.hbs"
cargo about generate --locked -m "$manifest" -o "$crates" "$here/crates.hbs"

tab=$(printf '\t')
while IFS=$tab read -r crate manifest; do
    root=$(dirname "$(printf '%s' "$manifest" | tr '\\' /)")
    for notice in "$root"/NOTICE*; do
        [ -f "$notice" ] || continue
        {
            printf '\n================================================================================\n'
            printf '%s: %s\n\n' "$crate" "$(basename "$notice")"
            cat "$notice"
        } >>"$out"
    done
done <"$crates"