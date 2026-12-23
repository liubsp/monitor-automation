#!/bin/sh
# Writes the third-party notices of the programs built for the target named by
# the first argument to the file named by the second: the licence texts of the
# packages the programs build in, each package's NOTICE file, which Apache-2.0
# requires to be passed on, and Rust's own notices. Needs cargo-about.
set -eu

target=$1
out=$2
here=$(dirname "$0")
crates=$(mktemp)
trap 'rm -f "$crates"' EXIT

manifest=$here/../Cargo.toml
cargo about generate --locked --fail --target "$target" -m "$manifest" -o "$out" "$here/notices.hbs"
cargo about generate --locked --target "$target" -m "$manifest" -o "$crates" "$here/crates.hbs"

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

# Rust's own notices, for its standard library: a page, taken without its markup.
library=$(rustc --print sysroot | tr '\\' /)/share/doc/rust/COPYRIGHT-library.html
{
    printf '\n================================================================================\n'
    sed -e 's/<[^>]*>//g' -e 's/^[[:space:]]*//' -e 's/&#34;/"/g' -e "s/&#39;/'/g" \
        -e 's/&#60;/</g' -e 's/&#62;/>/g' -e 's/&amp;/\&/g' "$library" | cat -s
} >>"$out"
