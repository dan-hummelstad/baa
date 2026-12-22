#!/usr/bin/env bash
# Does the pinned Chromium, with this checkout's chromium/, prepare, generate and compile here?
# For a new Chromium version or a refreshed patch set, before a CI chain that takes a day and
# stops at its first error: source prep as CI's first phase does it, gn gen with the dev and the
# release args, then the targets named, going on after an error so that one run shows them all.
#   chromium/local-check.sh [target...]     no target: stop after gn gen
#   chromium/local-check.sh chrome/browser/resources/settings:build_ts baa
# A component build: it proves that sources compile, not that the official build links.
# It has its own tree, /Users/Shared/hb-check, because siso keys by absolute path and
# /Users/Shared/hb is the dev tree of what main builds. The first run for a Chromium version
# downloads it (30 GB, most of an hour) and keeps it unpatched; every run starts from a
# copy-on-write clone of that, since the prep steps cannot be undone. A file that comes out the
# same as last time keeps its mtime, so a second run compiles only what a fix changed.
set -euo pipefail
CR=$(cd "$(dirname "$0")" && pwd)
ROOT=/Users/Shared/hb-check
CACHE=/Users/Shared/hb-downloads
PREP=$ROOT/prep
TREE=$ROOT/tree
PRISTINE=$ROOT/pristine-$(cat "$CR/helium/chromium_version.txt")
RSYNC=/opt/homebrew/bin/rsync  # the rsync CI uses

! pgrep -x siso >/dev/null || { echo "a siso build is running; wait for it" >&2; exit 1; }
python3 -c 'import PIL, requests' || { echo "prep needs: python3 -m pip install --user --break-system-packages pillow requests" >&2; exit 1; }
source "$CR/own-dir.sh"
mkdir -p "$ROOT" "$CACHE"
mine "$ROOT" "$ROOT"
mine "$CACHE" "$CACHE"

rm -rf "$PREP"; mkdir "$PREP"
cp -R "$CR/helium" "$CR/helium-macos" "$CR/patches" "$CR/baa" "$CR/vendor" "$PREP/"
rm -rf "$PREP/helium-macos/build"; mkdir "$PREP/helium-macos/build"
ln -s "$CACHE" "$PREP/helium-macos/build/download_cache"
cd "$PREP/helium-macos"
source devutils/shared.sh
if [ ! -d "$PRISTINE" ]; then
  rm -rf "$ROOT"/pristine-*  # one version at a time
  fetch_sources false
  mv "$_src_dir" "$PRISTINE"
fi
cp -c -R "$PRISTINE" "$_src_dir"
# ponytail: the uBlock and Sparkle archives are unpacked in the kept download. After a change
# to chromium/vendor or a downloads.ini: rm -rf /Users/Shared/hb-check/pristine-*
fetch_sources() { :; }
prepare_sources false

# By content, no times: a changed file gets a new mtime and rebuilds, the rest stay.
if [ -d "$TREE" ]; then
  "$RSYNC" -rlpc --delete --exclude=/helium-macos/build/src/out --exclude=/helium-macos/build/download_cache "$PREP/" "$TREE/"
  rm -rf "$PREP"
else
  mv "$PREP" "$TREE"
fi

cd "$TREE/helium-macos"
_root_dir=$TREE/helium-macos
source devutils/shared.sh
# The release args are only generated, to find an arg or a file that only that build names.
(_out_dir=$_src_dir/out/ReleaseArgs; write_gn_args arm64 release; gn_gen; rm -rf "$_out_dir")
write_gn_args arm64 dev
gn_gen
[ $# -gt 0 ] || { echo "local-check: sources prepare and gn gen passes for dev and release. Name targets to compile them"; exit 0; }
cd "$_src_dir"
SISO_PATH="$_siso_path" caffeinate -i python3 "$_depot_tools_dir/autoninja.py" -C "$_out_dir" -k 0 "$@"
