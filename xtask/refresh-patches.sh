#!/usr/bin/env bash
# usage: xtask/refresh-patches.sh start | go | save | at <patch> | fetch <path>...
#
# Brings chromium/'s patches to the Chromium in chromium/helium/chromium_version.txt, one at a
# time and in the build's order. Text only: it needs no Chromium tree and compiles nothing.
#
#   start          make the tree (the files the patches touch, unpatched), then go
#   go             throw away edits that are not saved, then apply patches after the last good one.
#                  A patch that applies only at other line numbers is rewritten with the new ones.
#                  Stops at a patch that rejects or needs fuzz
#   save           write the tree's edits to the patch it stopped at, then go
#   at <patch>     go back to a patch and stop with it applied but not saved, to change it. For a new
#                  patch, add it to its series first: with no file yet, the tree is what it builds on
#   fetch <path>   add files of that Chromium the tree does not hold (code that moved)
#
# A milestone: start; fix the files it names and delete the .rej files; save; again until it says
# all patches apply; then xtask/check-patches.sh, and read `git diff chromium/`.
# To replace a patch file with another version of it: copy it in, then go.
# To drop a patch: delete the file and its line in the series, then go.
# <patch> is the file's path from the repository's root. The tree is
# ~/Library/Caches/baa-check-patches/refresh, one git commit per patch: `git diff` there shows
# the edits to save, `git log -p -- <path>` what the patches before did to a file.
set -euo pipefail
cd "$(dirname "$0")/.."
C=${XDG_CACHE_HOME:-$HOME/Library/Caches}/baa-check-patches
S=$C/src
R=$C/refresh
T=$(mktemp -d)
trap 'rm -rf "$T"' EXIT

die() { echo "refresh-patches: $*" >&2; exit 1; }
tree() { git -C "$R" -c core.hooksPath=/dev/null -c commit.gpgsign=false -c gc.auto=0 "$@"; }
commit() { tree commit -q --allow-empty -m "$1"; }

for d in chromium/helium/patches chromium/helium-macos/patches chromium/patches; do
  sed -E 's/(^| +)#.*//; /^ *$/d' "$d/series" | sed "s|^|$d/|"
done > "$T/series"

# The series entry <offset> lines from <patch>; nothing when there is none.
entry() {
  local n
  n=$(grep -nxF "$1" "$T/series" | cut -d: -f1)
  [ -n "$n" ] || die "$1 is in no series"
  [ $((n + $2)) -lt 1 ] || sed -n "$((n + $2))p" "$T/series"
}

# The patch the next `go` applies, or the one the tree has stopped at.
current() {
  local last
  last=$(tree log -1 --format=%s --grep='^patch ' | cut -d' ' -f2)
  if [ -n "$last" ]; then entry "$last" 1; else head -1 "$T/series"; fi
}

fetch() {
  local f d
  for f; do
    # Upstream's text would undo what the patches before did to it.
    [ ! -e "$R/$f" ] || continue
    d=$(dirname "$f")
    while [ ! -e "$S/$d/.git" ]; do d=$(dirname "$d"); done
    # A file of its own first: a failed `git show` must not leave an empty one in the tree.
    git -C "$S/$d" show "HEAD:${f#"$d"/}" > "$T/file" || return 1
    mkdir -p "$R/$(dirname "$f")"
    cp "$T/file" "$R/$f"
    tree add -f -- "$f"
    tree commit -q -m "chromium $f" -- "$f"
  done
}

# 0: applied as written. 1: applied, at other line numbers. 2: rejects or fuzz.
apply() {
  # --verbose: without it this Mac's patch says nothing of an offset or of fuzz.
  local f flags=(-p1 --verbose --forward --no-backup-if-mismatch -d "$R" -i "$PWD/$1")
  sed -n 's|^--- a/||p' "$1" | while read -r f; do
    [ -e "$R/$f" ] || fetch "$f" 2> /dev/null || echo "  not in this Chromium: $f"
  done
  if patch "${flags[@]}" --fuzz=0 --dry-run > "$T/out" 2>&1 && ! grep -q '(offset' "$T/out"; then
    patch "${flags[@]}" --fuzz=0 > /dev/null
    return 0
  fi
  # The build's own flags (utils/patches.py), so nothing it accepts is called a reject here.
  patch "${flags[@]}" --ignore-whitespace > "$T/out" 2>&1 < /dev/null || return 2
  ! grep -q 'with fuzz' "$T/out" || return 2
  return 1
}

# quilt's format, which every patch here has: no `diff --git` or index lines, no timestamps, the
# text above the first file kept, files in the order they had, 40 characters after the @@.
write() {
  : > "$T/head"
  : > "$T/order"
  if [ -e "$1" ]; then
    sed -nE '/^--- (a\/|\/dev\/null)/q; p' "$1" > "$T/head"
    sed -n 's|^+++ b/||p' "$1" > "$T/order"
  fi
  tree add -Af
  tree diff --cached --no-color --no-ext-diff --no-renames --no-indent-heuristic -U3 -O"$T/order" |
    awk '/^diff --git / { header = 1; next }
         header && /^(---|\+\+\+) / { sub(/\t$/, "") }
         /^@@ / { header = 0; match($0, /^@@ [^@]* @@ ?/); $0 = substr($0, 1, RLENGTH + 40); sub(/ +$/, "") }
         header && !/^(---|\+\+\+) / { next }
         { print }' > "$T/body"
  [ -s "$T/body" ] || die "the tree has no edits: to drop $1, delete it and its line in the series, then go"
  mkdir -p "$(dirname "$1")"
  cat "$T/head" "$T/body" > "$1"
}

go() {
  local p rc
  tree reset -q --hard
  tree clean -qfdx
  while p=$(current) && [ -n "$p" ]; do
    rc=0
    apply "$p" || rc=$?
    if [ $rc = 2 ]; then
      echo "STOPPED at $p"
      grep -E '^(Patching|Hunk|[0-9]+ out of)|^No such' "$T/out" | grep -v 'succeeded at [0-9]*\.$'
      echo "Fix it in $R, delete the .rej files, then: xtask/refresh-patches.sh save"
      exit 1
    fi
    [ $rc = 0 ] || { write "$p"; echo "new line numbers: $p"; }
    tree add -Af
    commit "patch $p"
  done
  echo "refresh-patches: all $(wc -l < "$T/series" | tr -d ' ') patches apply exactly"
}

[ "${1:-}" = start ] || [ -d "$R/.git" ] || [ $# = 0 ] || [ "$1" = --help ] || die "no tree: start first"
case "${1:-}" in
  start)
    xtask/check-patches.sh --unpatched
    rm -rf "$R"
    cp -Rc "$S" "$R"
    find "$R" -name .git -prune -exec rm -rf {} +
    git init -q "$R"
    tree add -Af
    commit "chromium $(cat chromium/helium/chromium_version.txt)"
    go ;;
  go) go ;;
  save)
    p=$(current)
    [ -n "$p" ] || die "every patch is applied: use at <patch>"
    rej=$(find "$R" -name '*.rej')
    [ -z "$rej" ] || die "still to do, or to delete:"$'\n'"$rej"
    find "$R" -name '*.orig' -delete
    write "$p"
    commit "patch $p"
    echo "saved: $p"
    go ;;
  at)
    p=${2:?a patch}
    before=$(entry "$p" -1)
    if [ -n "$before" ]; then
      to=$(tree log --format='%H %s' | awk -v s="patch $before" 'substr($0, 42) == s && !n++ { print $1 }')
      [ -n "$to" ] || die "the tree is not that far yet: go"
    else
      to=$(tree rev-list --max-parents=0 HEAD)
    fi
    tree reset -q --hard "$to"
    tree clean -qfdx
    [ ! -e "$p" ] || apply "$p" || grep -E '^(Patching|Hunk|[0-9]+ out of)' "$T/out"
    echo "at $p: edit $R, then: xtask/refresh-patches.sh save" ;;
  fetch) shift; fetch "$@" ;;
  *) sed -nE '2,/^set /{/^#/s/^# ?//p;}' "$0" ;;
esac
