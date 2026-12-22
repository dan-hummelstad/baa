#!/usr/bin/env bash
# pack-tree-win.sh <dir>: packs <dir> of the current directory into tree.zip beside it, with
# tree.zip.sha256. chromium-win-phase.yml's hand-off; pack-tree.sh is the macOS one.
# A zip from 7-Zip, because it keeps NTFS's sub-second mtimes, which siso compares, and the
# image has it; tar in Git Bash takes hours over a million files.
# As in pack-tree.sh, the exit status does not decide whether the hours in the tree are kept
# (7-Zip exits 1 over one file it could not read): the archive does.
set -uo pipefail
ZIP=${SEVENZIP:-7z}
rm -f tree.zip tree.zip.sha256
"$ZIP" a -tzip -mx=3 -mtc=on -bso0 -bsp0 tree.zip "$1"
code=$?
if [ "$code" != 0 ]; then
  # Through a file: grep -q closes a pipe early, and pipefail calls that a failure.
  if ! { "$ZIP" t -bso0 -bsp0 tree.zip && "$ZIP" l -slt tree.zip > tree.list &&
    grep -q '^Path = .*out.Default.\.siso_fs_state[[:space:]]*$' tree.list; }; then
    echo "::error::packing the tree failed (7-Zip exited $code) and the archive is not whole"
    exit 1
  fi
  rm tree.list
  echo "::warning::7-Zip exited $code, but the archive tests whole and holds siso's state: it is handed on"
fi
sha256sum tree.zip > tree.zip.sha256
