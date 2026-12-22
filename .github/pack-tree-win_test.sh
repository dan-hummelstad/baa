#!/usr/bin/env bash
# Offline test of pack-tree-win.sh, with whichever 7-Zip is here.
set -u
here=$(cd "$(dirname "$0")" && pwd)
real=$(command -v 7z || command -v 7zz) || { echo "FAIL: no 7-Zip to test with"; exit 1; }
T=$(mktemp -d)
trap 'rm -rf "$T"' EXIT
fail=0
tree() { # name [state]: a tree, with siso's state unless told otherwise
  mkdir -p "$T/$1/bw/src/out/Default"
  echo deps > "$T/$1/bw/src/out/Default/.siso_deps"
  [ "${2:-state}" = none ] || echo state > "$T/$1/bw/src/out/Default/.siso_fs_state"
  cd "$T/$1" || exit
}
mtime() { python3 -c 'import os, sys; print(os.stat(sys.argv[1]).st_mtime_ns // 1000)' "$1"; }
# shellcheck disable=SC2016 # the scripts expand these, not this one
{
# A 7-Zip that packs and then says one file could not be read.
printf '#!/usr/bin/env bash\n"%s" "$@"; code=$?; [ "$1" != a ] || code=1; exit $code\n' "$real" > "$T/warns"
# One that dies and leaves half an archive.
printf '#!/usr/bin/env bash\n[ "$1" = a ] || exec "%s" "$@"\necho half > tree.zip; exit 2\n' "$real" > "$T/dies"
}
chmod +x "$T/warns" "$T/dies"

tree clean
SEVENZIP=$real "$here/pack-tree-win.sh" bw >/dev/null 2>&1 || { echo "FAIL: a clean pack failed"; fail=1; }
sha256sum -c tree.zip.sha256 >/dev/null 2>&1 || { echo "FAIL: no checksum of the archive"; fail=1; }
"$real" x -oback tree.zip >/dev/null
[ "$(mtime bw/src/out/Default/.siso_deps)" = "$(mtime back/bw/src/out/Default/.siso_deps)" ] || { echo "FAIL: the archive lost the mtimes' sub-second part"; fail=1; }

tree warned
SEVENZIP=$T/warns "$here/pack-tree-win.sh" bw >/dev/null 2>&1 || { echo "FAIL: a whole archive was thrown away over 7-Zip's exit status"; fail=1; }

tree stateless none
SEVENZIP=$T/warns "$here/pack-tree-win.sh" bw >/dev/null 2>&1 && { echo "FAIL: 7-Zip failed and the archive has no siso state, yet it was handed on"; fail=1; }

tree dead
SEVENZIP=$T/dies "$here/pack-tree-win.sh" bw >/dev/null 2>&1 && { echo "FAIL: half an archive was handed on"; fail=1; }

[ $fail -eq 0 ] && echo "pack-tree-win.sh: ok"
exit $fail
