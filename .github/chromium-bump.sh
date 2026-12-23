#!/usr/bin/env bash
# The parts of chromium-bump.yml that decide or change something; chromium-bump_test.sh tests them.
#   decide <pin> <newest> <runs.json>   what to do, one action a line
#   carry <newest> main|<version>       make bot/chromium-<newest> here, from main or that bot branch
#   refused <version>                   the error line for a check-patches.sh log on stdin
#   base <commit>                       the failed run whose tree a build of <commit> goes on from
#   dropped <run>                       true when GitHub ended the run without a job failing
set -euo pipefail

PIN=chromium/helium/chromium_version.txt

version() { [[ $1 =~ ^[0-9]+(\.[0-9]+){3}$ ]]; }
newer() { [ "$1" != "$2" ] && [ "$(printf '%s\n%s\n' "$1" "$2" | sort -V | tail -1)" = "$1" ]; }

# <newest> is chromium-next.sh's answer: empty when nothing above the pin is tagged. Stdin has the
# bot branches, "<commit> <version>" a line. Actions:
#   building <run> <branch>          wait: one engine build at a time
#   delete <version> <commit>        main is already there or past it
#   ignored <version>                an older bot branch beside the one worked on
#   make <version> main|<version>    then build it
#   build <version> <commit>
#   stuck <version> <run> <conclusion>
#   none
decide() {
  local pin=$1 new=$2 runs=$3 sha v busy run top='' head='' waiting=''
  version "$pin" || { echo "'$pin' is not a Chromium version" >&2; return 1; }
  [ -z "$new" ] || version "$new" || { echo "'$new' is not a Chromium version" >&2; return 1; }
  # chromium.yml has always run before, so an empty list is a bad answer, not "never built".
  jq -se 'length == 1 and (.[0] | type == "array" and length > 0
    and all(.[]; (.databaseId | type == "number")
      and all(.headSha, .headBranch, .displayTitle, .status; type == "string" and . != "")))' "$runs" >/dev/null ||
    { echo "the list of chromium.yml runs is empty or malformed" >&2; return 1; }

  # Any branch, not only a bot's: a dispatch would replace a run that waits in chromium.yml's
  # concurrency group. Before the deletes, because the land job is still using its branch
  # after it has moved main.
  busy=$(jq -r 'map(select(.status != "completed"))[0] // empty | "\(.databaseId) \(.headBranch)"' "$runs")
  if [ -n "$busy" ]; then echo "building $busy"; return; fi

  while read -r sha v; do
    version "$v" || continue
    if ! newer "$v" "$pin"; then echo "delete $v $sha"; continue; fi
    waiting+="$v"$'\n'
    if [ -z "$top" ] || newer "$v" "$top"; then top=$v head=$sha; fi
  done

  if [ -n "$new" ] && newer "$new" "${top:-$pin}"; then echo "make $new ${top:-main}"; return; fi
  if [ -z "$top" ]; then echo none; return; fi
  for v in $waiting; do [ "$v" = "$top" ] || echo "ignored $v"; done
  # Only a real release build counts as this commit's attempt, not a dev or a budget test run.
  run=$(jq -r --arg sha "$head" 'map(select(.headSha == $sha and .displayTitle == "chromium release"))
    | max_by(.databaseId) // empty | "\(.databaseId) \(.conclusion)"' "$runs")
  if [ -n "$run" ]; then echo "stuck $top $run"; else echo "build $top $head"; fi
}

# Runs git only: nothing from the bot branch is executed with the token that can push.
carry() {
  local new=$1 from=$2
  if [ "$from" = main ]; then
    git switch -qc "bot/chromium-$new" origin/main
  else
    git switch -qc "bot/chromium-$new" "origin/bot/chromium-$from"
    if ! git rebase -q origin/main >&2; then
      git rebase --abort
      echo "::warning::bot/chromium-$from does not rebase onto main, so bot/chromium-$new keeps its commits as they were. The land job rebases too and will stop at the same conflict"
    fi
  fi
  echo "$new" > "$PIN"
  git commit -qm "chromium: Chromium $new" "$PIN"
}

refused() {
  local patch
  patch=$(sed -n 's/.*\* Applying \(strictly \)\{0,1\}\([^ ]*\) (.*/\2/p' | tail -1)
  if [ -n "$patch" ]; then
    echo "$patch does not apply to Chromium $1. bot/chromium-$1 is pushed and not built: refresh the patches on it (.claude/skills/chromium-patches) and push; the next run builds it"
  else
    echo "xtask/check-patches.sh stopped on bot/chromium-$1 before it applied a patch, so nothing was built: read its log above. The next run tries again; if it stops there too, see .claude/skills/chromium-patches"
  fi
}

# chromium.yml by itself goes on from the newest finished tree of the milestone, and fails when it
# is given a run it cannot use. So name a run only when a bot build that stopped half-way left a
# tree of this milestone and no finished one is newer. Its artifacts are looked at first: they
# expire (7 days), and a run that died in source prep has none.
base() {
  local want xcode runs id sha branch arts tree its
  want=$(file_at "$PIN" "$1")
  version "$want"
  xcode=$(file_at .github/workflows/chromium.yml "$1" | sed -n '/^      xcode:$/,/default:/s/^ *default: "\(.*\)"$/\1/p')
  [ -n "$xcode" ] || { echo "no default Xcode in chromium.yml" >&2; return 1; }
  export TREE=chromium-tree-xcode$xcode
  # No tree outlives 30 days, and a run takes a few: older ones are not worth a request each.
  runs=$(gh run list --workflow chromium.yml --status completed -L 50 --json databaseId,headSha,headBranch,displayTitle,event,createdAt \
    -q '.[] | select(.displayTitle == "chromium release" and .event == "workflow_dispatch" and (.createdAt | fromdate) > now - 35 * 86400)
      | "\(.databaseId) \(.headSha) \(.headBranch)"')
  while read -r id sha branch; do
    [ -n "$id" ] || continue
    arts=$(gh api "repos/$GITHUB_REPOSITORY/actions/runs/$id/artifacts?per_page=100" -q '[.artifacts[] | select(.expired | not)]')
    tree=$("$(dirname "$0")/tree-name.sh" <<< "$arts")
    [ -n "$tree" ] || continue
    its=$(file_at "$PIN" "$sha")
    [ "${its%%.*}" = "${want%%.*}" ] || continue
    [ "$tree" != "$TREE" ] || return 0
    case $branch in bot/chromium-*) echo "$id"; return ;; esac
  done <<< "$runs"
}
# A run GitHub ended by itself: no job failed and one was cancelled, which is what a job that no
# runner came for looks like. The commit has not had its attempt.
dropped() {
  local ends
  ends=$(gh api "repos/$GITHUB_REPOSITORY/actions/runs/$1/jobs?per_page=100" -q '.jobs[].conclusion')
  ! grep -qxE 'failure|timed_out' <<< "$ends" && grep -qx cancelled <<< "$ends"
}

file_at() { gh api -H 'Accept: application/vnd.github.raw' "repos/$GITHUB_REPOSITORY/contents/$1?ref=$2"; }

"$@"
