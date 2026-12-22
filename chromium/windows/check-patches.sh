#!/usr/bin/env bash
# xtask/check-patches.sh for the Windows list: do chromium/helium's patches, then what
# prepare.py applies on Windows, apply to the pinned Chromium? Minutes, on a Mac or Linux,
# where the build would only say so after most of an hour.
set -euo pipefail
cd "$(dirname "$0")/../.."
T=$(mktemp -d)
trap 'rm -rf "$T"' EXIT
mkdir "$T/xtask"
cp xtask/check-patches.sh "$T/xtask/"
cp -R chromium "$T/"
rm -r "$T/chromium/helium-macos/patches" "$T/chromium/patches"
mkdir "$T/chromium/helium-macos/patches"
: > "$T/chromium/helium-macos/patches/series"
python3 chromium/windows/prepare.py patches "$T/chromium/patches"
"$T/xtask/check-patches.sh"
