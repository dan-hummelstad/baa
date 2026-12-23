#!/usr/bin/env bash
# Offline test of chromium-bump.sh; ci.yml runs it on every push.
set -u
cd "$(dirname "$0")" || exit
S=$PWD/chromium-bump.sh
T=$(mktemp -d)
trap 'rm -rf "$T"' EXIT
fail=0
is() { [ "$2" = "$3" ] || { echo "FAIL $1: got '$2', want '$3'"; fail=1; }; }

# --- decide ---
A=aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
B=bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb
PIN=158.0.8127.90 W=160.0.8195.45 N=160.0.8195.50
run() { # id commit branch status conclusion [title]
  printf '{"databaseId":%s,"headSha":"%s","headBranch":"%s","status":"%s","conclusion":"%s","displayTitle":"%s"}' "$1" "$2" "$3" "$4" "$5" "${6:-chromium release}"
}
OLD_RUN=$(run 1 cccc main completed success)
decided() { # name want newest runs [bot branch lines...]
  local name=$1 want=$2 new=$3 runs=$4 got
  shift 4
  printf '%s' "$runs" > "$T/runs.json"
  got=$(for b in "$@"; do echo "$b"; done | "$S" decide "$PIN" "$new" "$T/runs.json" 2>/dev/null) || got="exit $? $got"
  is "$name" "$got" "$want"
}
decided "nothing newer" none "" "[$OLD_RUN]"
decided "newer build, no bot branch" "make $W main" $W "[$OLD_RUN]"
decided "bot branch older than main" "delete 158.0.8127.9 $A"$'\n'none "" "[$OLD_RUN]" "$A 158.0.8127.9"
decided "bot branch at main's version" "delete $PIN $A"$'\n'"make $W main" $W "[$OLD_RUN]" "$A $PIN"
for s in queued in_progress pending waiting requested; do
  decided "bot branch with a run $s" "building 7 bot/chromium-$W" $N "[$(run 7 $A bot/chromium-$W $s ''),$OLD_RUN]" "$A $W"
done
decided "a run on any other branch is waited for too" "building 7 engine/x" $W "[$(run 7 $B engine/x in_progress ''),$OLD_RUN]"
decided "nothing is deleted while the land job may still run" "building 7 bot/chromium-$PIN" "" "[$(run 7 $A bot/chromium-$PIN in_progress '')]" "$A $PIN"
decided "new head on the bot branch, never built" "build $W $B" $W "[$(run 7 $A bot/chromium-$W completed failure),$OLD_RUN]" "$B $W"
decided "head already failed" "stuck $W 7 failure" $W "[$(run 7 $A bot/chromium-$W completed failure),$OLD_RUN]" "$A $W"
decided "head built twice by hand: the last run is named" "stuck $W 9 cancelled" $W "[$(run 7 $A bot/chromium-$W completed failure),$(run 9 $A bot/chromium-$W completed cancelled)]" "$A $W"
decided "a dev run is not the head's attempt" "build $W $A" $W "[$(run 7 $A bot/chromium-$W completed success 'chromium dev')]" "$A $W"
decided "a newer Chrome build replaces a stuck bump" "make $N $W" $N "[$(run 7 $A bot/chromium-$W completed failure)]" "$A $W"
decided "a newer Chrome build replaces an unbuilt bump" "make $N $W" $N "[$OLD_RUN]" "$A $W"
decided "two bot branches: the newer one is worked on" "ignored 159.0.8154.59"$'\n'"build $W $B" $W "[$OLD_RUN]" "$B $W" "$A 159.0.8154.59"
decided "two bot branches and a newer Chrome build: the newer one is carried" "make $N $W" $N "[$OLD_RUN]" "$A 159.0.8154.59" "$B $W"
decided "a bot branch newer than the feed's answer is kept" "build $W $A" "" "[$OLD_RUN]" "$A $W"
decided "a branch that only looks like a bot's is left alone" none "" "[$OLD_RUN]" "$A $W-fix"
decided "gh says nothing" "exit 1 " $W "" "$A $W"
decided "gh lists no run" "exit 1 " $W "[]" "$A $W"
decided "gh answers with an error" "exit 1 " $W '{"message":"Bad credentials"}' "$A $W"
decided "gh leaves a field out" "exit 1 " $W '[{"databaseId":7}]' "$A $W"
decided "a version that is not one" "exit 1 " '160.0.1.2;id' "[$OLD_RUN]"
got=$("$S" decide "" $W "$T/runs.json" 2>/dev/null </dev/null) && { echo "FAIL: no pin must fail"; fail=1; }

# --- refused ---
got=$(printf 'INFO: * Applying a.patch (1/3)\npatching file x\nINFO: * Applying b.patch (2/3)\nHunk #1 FAILED at 1.\n' | "$S" refused $W)
is "the patch that stopped it is named" "${got%% *}" b.patch
got=$(echo "fatal: unable to access" | "$S" refused $W)
is "a check that never reached a patch blames none" "${got%% *}" xtask/check-patches.sh

# --- carry ---
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1
export GIT_AUTHOR_NAME=t GIT_AUTHOR_EMAIL=t@t GIT_COMMITTER_NAME=t GIT_COMMITTER_EMAIL=t@t
F=chromium/helium/chromium_version.txt
repo() { # a clone whose origin has main and a bot branch with a hand fix, and main has moved on
  rm -rf "$T/origin" "$T/clone"
  git init -q -b main "$T/origin"
  (
    cd "$T/origin" || exit
    mkdir -p chromium/helium
    echo $PIN > $F; echo one > fixed; git add .; git commit -qm base
    git switch -qc bot/chromium-$W
    echo $W > $F; git commit -qam "chromium: Chromium $W"
    echo "hand fix" > fixed; git commit -qam fix
    git switch -q main
    echo "$1" > "$2"; git add .; git commit -qm "main moved"
  )
  git clone -q "$T/origin" "$T/clone"
}
carried() { (cd "$T/clone" && "$S" carry "$1" "$2" 2>/dev/null); }
in_clone() { git -C "$T/clone" "$@"; }

repo x other
carried $W main
is "from main: the pin" "$(in_clone show bot/chromium-$W:$F)" $W
is "from main: one commit" "$(in_clone log --format=%s origin/main..bot/chromium-$W)" "chromium: Chromium $W"

repo x other
is "clean rebase: no warning" "$(carried $N $W)" ""
is "clean rebase: the pin" "$(in_clone show bot/chromium-$N:$F)" $N
is "clean rebase: the hand fix comes along" "$(in_clone show bot/chromium-$N:fixed)" "hand fix"
is "clean rebase: on top of main" "$(in_clone merge-base bot/chromium-$N origin/main)" "$(in_clone rev-parse origin/main)"

repo "main's own" fixed
case $(carried $N $W) in ::warning::*) ;; *) echo "FAIL conflict: no warning"; fail=1 ;; esac
is "conflict: the commits stay as they were" "$(in_clone rev-parse bot/chromium-$N~1)" "$(in_clone rev-parse origin/bot/chromium-$W)"
is "conflict: the pin" "$(in_clone show bot/chromium-$N:$F)" $N
is "conflict: nothing left half done" "$(in_clone status --porcelain)" ""

# --- base ---
export GITHUB_REPOSITORY=o/r
# Stands in for GitHub. $RUNS: "id commit branch" lines, newest first. $TREES: "id artifact" lines.
# A commit is "<version>-<anything>".
# shellcheck disable=SC2329 # chromium-bump.sh calls it
gh() {
  local all="$*"
  case $all in
    "run list "*) echo "$RUNS" ;;
    *"/contents/chromium/helium/"*) local at=${all##*ref=}; echo "${at%%-*}" ;;
    *"/contents/.github/workflows/chromium.yml"*) cat "$YML" ;;
    *"/jobs?"*) [ -n "${JOBS:-}" ] || return 1; tr ' ' '\n' <<< "$JOBS" ;;
    *"/artifacts?"*) local id=${all##*/runs/}; id=${id%%/*}
      [ "$id" != "${BROKEN:-}" ] || return 1
      echo "$TREES" | jq -Rn --arg id "$id" '[inputs | split(" ") | select(.[0] == $id) | {name: .[1]}]' ;;
    *) echo "unexpected: gh $all" >&2; return 1 ;;
  esac
}
export -f gh
YML=$PWD/workflows/chromium.yml
TREE=chromium-tree-xcode$(sed -n 's/^        default: "\([0-9.]*\)"$/\1/p' "$YML" | head -1)
export YML
base() { # name want
  is "$1" "$("$S" base $N-head 2>/dev/null || echo "exit $?")" "$2"
}
export RUNS="9 $N-b bot/chromium-$N
8 $W-a bot/chromium-$W
7 158.0.1.1-m main" TREES
TREES="8 $TREE-phase3
7 $TREE" base "the last failed run has no tree, the one before it has" 8
TREES="9 $TREE-phase1
8 $TREE-phase3" base "the newest tree wins" 9
TREES="7 $TREE" base "every bot tree has expired: the default" ""
TREES="" base "no tree at all: the default" ""
TREES="8 chromium-tree-xcode1.0-phase3" base "another Xcode's tree" ""
RUNS="8 159.0.1.1-a bot/chromium-159.0.1.1" TREES="8 $TREE-phase3" base "another milestone's tree" ""
RUNS="9 $W-x engine/x
8 $W-a bot/chromium-$W" TREES="9 $TREE
8 $TREE-phase3" base "a finished tree is newer: the default takes it" ""
RUNS="9 $W-x engine/x
8 $W-a bot/chromium-$W" TREES="9 $TREE-phase1
8 $TREE-phase3" base "a half-built tree of another branch is passed over" 8
RUNS="" TREES="" base "no runs" ""
BROKEN=9 TREES="8 $TREE-phase3" base "GitHub does not answer: no guess" "exit 1"

# --- dropped ---
dropped() { # name want job conclusions
  is "$1" "$(JOBS=$3 "$S" dropped 5 >/dev/null 2>&1; echo $?)" "$2"
}
export JOBS
dropped "no runner came for the second phase" 0 "success cancelled skipped skipped"
dropped "a phase failed" 1 "success failure skipped"
dropped "a phase failed and the land job was cancelled" 1 "success failure cancelled"
dropped "a phase ran out of time" 1 "success timed_out skipped"
dropped "every job passed" 1 "success success"
dropped "GitHub does not answer" 1 ""

[ $fail -eq 0 ] && echo "chromium-bump.sh: ok"
exit $fail
