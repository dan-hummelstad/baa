#!/usr/bin/env bash
# Offline test of win-base-tree.sh: gh answers from files.
set -u
here=$(cd "$(dirname "$0")" && pwd)
R=dan-hummelstad/baa
T=$(mktemp -d)
trap 'rm -rf "$T"' EXIT
export T TREE=chromium-win-tree-dev PATH="$T:$PATH"
cat > "$T/gh" <<'G'
#!/usr/bin/env bash
# gh api <path> [-q <filter>]
f=$T/$(tr '/?&=' '____' <<<"$2")
[ -f "$f" ] || exit 1
if [ "${3:-}" = -q ]; then jq -r "$4" "$f"; else cat "$f"; fi
G
chmod +x "$T/gh"
fail=0
put() { cat > "$T/$(tr '/?&=' '____' <<<"$1")"; }
run() { # id event path head_repo branch chromium artifact...
  local id=$1; shift
  printf '{"event":"%s","path":"%s","head_repository":{"full_name":"%s"},"repository":{"full_name":"%s"},"head_branch":"%s","head_sha":"sha%s"}' \
    "$1" "$2" "$3" "$R" "$4" "$id" | put "repos/$R/actions/runs/$id"
  jq -n --arg v "$(printf %s "$5" | base64)" '{content: $v}' | put "repos/$R/contents/chromium/helium/chromium_version.txt?ref=sha$id"
  shift 5
  printf '%s\n' "$@" | jq -R '{name: ., expired: false}' | jq -s '{artifacts: .}' | put "repos/$R/actions/runs/$id/artifacts?per_page=100"
}
says() { # want run
  got=$("$here/win-base-tree.sh" $R "$2" 160.0.8195.45 2>/dev/null | tr '\n' ' ')
  [ "$got" = "$1" ] || { echo "FAIL: base '$2' said '$got', not '$1'"; fail=1; }
}
W=.github/workflows/chromium-win.yml V=160.0.8195.40 P=$TREE-phase
run 1 workflow_dispatch $W $R main $V ${P}1 ${P}1.sha256 ${P}2 ${P}2.sha256
run 2 push $W $R engine-win/dev-1 $V $TREE $TREE.sha256
run 3 push $W $R feat/x $V $TREE $TREE.sha256
run 4 pull_request $W $R engine-win/dev-1 $V $TREE $TREE.sha256
run 5 workflow_dispatch $W evil/baa main $V $TREE $TREE.sha256
run 6 workflow_dispatch .github/workflows/ci.yml $R main $V $TREE $TREE.sha256
run 7 workflow_dispatch $W $R main $V $TREE
run 8 workflow_dispatch $W $R main 159.0.8154.59 $TREE $TREE.sha256
run 9 workflow_dispatch $W $R main $V chromium-win-tree-check chromium-win-tree-check.sha256
says "run=1 name=${P}2 " 1
says "run=2 name=$TREE " 2
says "run=9 name=chromium-win-tree-check " 9
TREE=chromium-win-tree-release says '' 9
for bad in 3 4 5 6 7 8 10; do says '' $bad; done
says 'run= name= ' ''
echo '{"workflow_runs":[{"id":9},{"id":4},{"id":1},{"id":2}]}' | put "repos/$R/actions/workflows/chromium-win.yml/runs?status=completed&per_page=30"
says "run=2 name=$TREE " ''
[ $fail -eq 0 ] && echo "win-base-tree.sh: ok"
exit $fail
