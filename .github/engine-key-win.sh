#!/usr/bin/env bash
# The key of the Windows engine this checkout builds (the artifact is baa-win-engine-<key>):
# engine-key.sh for the inputs of chromium/windows/build.py. What only Windows builds from is in
# chromium/windows, which the macOS key leaves out, so a change there costs no macOS engine.
set -eu
cd "$(dirname "$0")/.."
git ls-tree HEAD:chromium helium baa patches vendor windows \
  helium-macos/patches/ungoogled-chromium/macos/fix-disabling-safebrowsing.patch | git hash-object --stdin
