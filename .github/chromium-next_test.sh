#!/usr/bin/env bash
# Offline test of chromium-next.sh; ci.yml runs it on every PR.
set -u
cd "$(dirname "$0")" || exit
feed() { printf '{"versions":['; printf '{"version":"%s"},' "$@" | sed 's/,$//'; printf ']}'; }
# Stands in for the network check: only the versions named in $HAVE have a tag.
# shellcheck disable=SC2329 # chromium-next.sh calls it
have() { case " $HAVE " in *" $1 "*) return 0 ;; *" down "*) return 128 ;; *) return 2 ;; esac; }
export -f have
export TAG_CHECK=have
fail=0
check() { # name want_version want_status current feed-versions...
  local name=$1 want=$2 status=$3 cur=$4
  shift 4
  got=$(feed "$@" | ./chromium-next.sh "$cur")
  rc=$?
  [ "$got" = "$want" ] && [ "$rc" = "$status" ] || { echo "FAIL $name: got '$got' ($rc), want '$want' ($status)"; fail=1; }
}

HAVE="157.0.8103.78 157.0.8103.79 158.0.8127.37" export HAVE
check "newest build that has a tag" 157.0.8103.79 0 157.0.8103.50 157.0.8103.80 157.0.8103.79 157.0.8103.50
check "numeric order, not text order" 157.0.8103.79 0 157.0.8103.9 157.0.8103.79 157.0.8103.9
check "nothing newer" "" 0 157.0.8103.79 157.0.8103.79 157.0.8103.50
check "never an older build" "" 0 157.0.8103.80 157.0.8103.79
check "a later milestone is taken" 158.0.8127.37 0 157.0.8103.50 158.0.8127.37 157.0.8103.79
check "a later milestone from its newest build" 158.0.8127.37 0 157.0.8103.79 158.0.8127.37 157.0.8103.79
check "a later milestone without a tag yet waits; the newest tagged build is taken" 157.0.8103.79 0 157.0.8103.50 158.0.8127.38 157.0.8103.79
check "a version that is not four numbers is dropped" "" 0 157.0.8103.50 '157.0.8103.79;id' '157.0.8103.79 x' 157.0.8103.50
HAVE="" check "no tag yet" "" 0 157.0.8103.50 157.0.8103.79
HAVE="157.0.8103.79 down" check "a tag that cannot be asked for is a failure, not a missing tag" "" 1 157.0.8103.50 157.0.8103.80 157.0.8103.79
echo '{}' | ./chromium-next.sh 157.0.8103.50 >/dev/null 2>&1 && { echo "FAIL: an empty feed must fail, not read as 'nothing newer'"; fail=1; }
printf '' | ./chromium-next.sh 157.0.8103.50 >/dev/null 2>&1 && { echo "FAIL: no feed at all must fail"; fail=1; }
exit $fail
