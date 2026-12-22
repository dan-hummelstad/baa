#!/usr/bin/env bash
# chromium-next.sh <current version>, with Google's version-history JSON for Chrome stable on stdin.
# Prints the newest stable build newer than <current>, of any milestone, that
# chromium.googlesource.com has a tag for (the build clones it), or nothing.
set -euo pipefail
cur=$1

# What chromium/helium/utils/clone.py checks out. 2: no such tag; anything else: git could not ask.
tagged() {
  git ls-remote --exit-code --tags https://chromium.googlesource.com/chromium/src "refs/tags/$1" >/dev/null 2>&1
}

# Versions are four dot-separated numbers; anything else in the feed is dropped, not passed on.
# Read into a variable so a broken feed fails here (set -e skips a failing `for` list).
all=$(jq -r '.versions[].version' | grep -E '^[0-9]+(\.[0-9]+){3}$' | sort -rVu)
for v in $all; do
  [ "$v" != "$cur" ] && [ "$(printf '%s\n%s\n' "$cur" "$v" | sort -V | tail -1)" = "$v" ] || break
  rc=0
  "${TAG_CHECK:-tagged}" "$v" || rc=$?
  case $rc in
    0) echo "$v"; exit 0 ;;
    2) ;;
    *) echo "could not ask chromium.googlesource.com for tag $v" >&2; exit 1 ;;
  esac
done
