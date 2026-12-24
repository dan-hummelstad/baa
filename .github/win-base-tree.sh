#!/usr/bin/env bash
# The tree a chromium-win.yml chain starts from, as run= and name= lines (both empty: none).
#   TREE=chromium-win-tree-<mode> win-base-tree.sh <owner/repo> <run id, or empty> <chromium version>
# A run id names one, finished or not; empty picks the newest finished tree of this mode.
#
# A tree's out/ is run by the next build, and any pull request can upload an artifact under any
# name, so only the producer counts: chromium-win.yml, of this repository, on a commit of this
# repository, started by hand.
# ponytail: a run that a push to engine-win/** started counts too. Before the workflow was on
# main that was how it ran, and only someone who can push here could start one; the trees of
# those runs are what a first dev or check chain from main goes on from. The last of them
# expires on 2027-01-22; then the push case goes.
set -eu
cd "$(dirname "$0")"
R=$1 want=$3

usable() { # run [finished]: prints the tree's artifact name
  local run sha arts name its
  run=$(gh api "repos/$R/actions/runs/$1") || return 1
  sha=$(jq -r --arg repo "$R" 'select(
    .path == ".github/workflows/chromium-win.yml"
    and (.event == "workflow_dispatch"
      or (.event == "push" and ((.head_branch // "") | startswith("engine-win/"))))
    and .head_repository.full_name == $repo
    and .repository.full_name == $repo) | .head_sha' <<<"$run")
  [ -n "$sha" ] || return 1
  arts=$(gh api "repos/$R/actions/runs/$1/artifacts?per_page=100" -q '[.artifacts[] | select(.expired | not)]') || return 1
  name=$(./tree-name.sh <<<"$arts")
  # check builds with dev's arguments (build.py's gn_args), so dev goes on from a check's tree,
  # when the run is named.
  [ -n "$name" ] || [ "$TREE" != chromium-win-tree-dev ] || [ -n "${2:-}" ] ||
    name=$(TREE=chromium-win-tree-check ./tree-name.sh <<<"$arts")
  [ -n "$name" ] || return 1
  [ -z "${2:-}" ] || [ "$name" = "$TREE" ] || return 1
  jq -e --arg n "$name.sha256" 'any(.name == $n)' <<<"$arts" >/dev/null || return 1
  # The same milestone, not the same build: sources are synced over the base by content.
  its=$(gh api "repos/$R/contents/chromium/helium/chromium_version.txt?ref=$sha" -q .content | base64 -d) || return 1
  [ "${its%%.*}" = "${want%%.*}" ] || return 1
  echo "$name"
}

run=$2 name=''
if [ -n "$run" ]; then
  name=$(usable "$run") || { echo "::error::run $run has no tree to go on from: it needs an unexpired $TREE of Chromium ${want%%.*}, with its checksum, from a chromium-win.yml run of this repository" >&2; exit 1; }
else
  # No list: the workflow has not run yet.
  for r in $(gh api "repos/$R/actions/workflows/chromium-win.yml/runs?status=completed&per_page=30" -q '.workflow_runs[].id' || true); do
    if name=$(usable "$r" finished); then run=$r; break; fi
  done
fi
printf 'run=%s\nname=%s\n' "$run" "$name"
