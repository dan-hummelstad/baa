#!/usr/bin/env bash
# Offline test of engine-key-win.sh and of what it must not do to engine-key.sh.
set -eu
cd "$(dirname "$0")"
here=$PWD
T=$(mktemp -d)
trap 'rm -rf "$T"' EXIT
fail=0
shared=helium-macos/patches/ungoogled-chromium/macos/fix-disabling-safebrowsing.patch
# prepare.py takes the same patch from helium-macos, and ls-tree is silent about a missing name.
grep -q "${shared#helium-macos/patches/}" ../chromium/windows/prepare.py || { echo "FAIL: prepare.py takes another macOS patch than the key has"; fail=1; }
for d in helium baa patches vendor windows $shared; do [ -e "../chromium/$d" ] || { echo "FAIL: chromium/$d is in the key and does not exist"; fail=1; }; done

cd "$T"
git init -q .
git config user.name test; git config user.email test@example.invalid
mkdir .github chromium
cp "$here/engine-key.sh" "$here/engine-key-win.sh" .github/
for d in helium helium-macos patches baa vendor windows; do mkdir -p "chromium/$d"; echo 1 > "chromium/$d/file"; done
mkdir -p "chromium/$(dirname $shared)"; echo 1 > "chromium/$shared"
keys() { git add -A; git commit -qm test; mac=$(.github/engine-key.sh); win=$(.github/engine-key-win.sh); }
keys
changes() { # path, then the keys that change: mac, win or both
  local m=$mac w=$win got=''
  echo changed >> "chromium/$1"; keys
  [ "$m" = "$mac" ] || got+=mac
  [ "$w" = "$win" ] || got+=win
  [ "$got" = "$2" ] || { echo "FAIL: a change to $1 changed '$got', not '$2'"; fail=1; }
}
changes windows/file win
changes helium-macos/file mac
changes "$shared" macwin
for d in helium baa patches vendor; do changes "$d/file" macwin; done
[ $fail -eq 0 ] && echo "engine-key-win.sh: ok"
exit $fail
