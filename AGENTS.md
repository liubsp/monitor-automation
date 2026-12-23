# Repository rules

## Scope

This repository contains a Rust tray app and command-line tool for Windows and macOS that switch monitor inputs over DDC/CI and protect OLED monitors. Keep operating-system code behind backend modules so the command, configuration, identity, and monitor-profile code remain portable.

## Verification

Run the focused test for each change. Before a push, run formatting checks, all tests, Clippy for all targets with warnings denied, and a release build.

## Privacy

Do not commit monitor serial numbers, device-instance paths, machine paths, captured EDID blocks, or raw diagnostic output. Synthetic test fixtures must not derive from attached hardware.

## Licensing and sources

The project is MIT licensed.

Code, dependencies, and assets may use MIT, MIT-0, Apache-2.0, BSD-2-Clause, BSD-3-Clause, ISC, Zlib, Unicode-3.0, CC0-1.0, and OFL-1.1. Do not add dependencies, copied code, or assets under other or unknown terms without first updating this policy and checking compatibility with the project license.

Sources may use ordinary publisher or author copyright, CC BY, CC0, or public-domain terms. Sources under share-alike, non-commercial, no-derivatives, or copyleft terms may be used for ideas only, with nothing copied. Skip sources whose terms restrict using learned facts or ideas in software products.

Real monitor manufacturers, model names, protocol names, and trademarks may appear when needed to identify compatible hardware. Do not imply endorsement.
