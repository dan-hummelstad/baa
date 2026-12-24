#!/usr/bin/env bash
set -u
cd "$(dirname "$0")" || exit
fail=0
says() { # want args...
  local want=$1; shift
  got=$(./win-inputs.sh "$@" 2>/dev/null | tr '\n' ' ')
  [ "$got" = "$want" ] || { echo "FAIL: $* said '$got', not '$want'"; fail=1; }
}
says 'mode=release base_run=12 budget_minutes= ' release 12 ''
says 'mode=dev base_run= budget_minutes=20 ' dev '' 20
says 'mode=check base_run=none budget_minutes= ' check none ''
says '' prod '' ''
says '' dev $'1\nx=1' ''
says '' dev '' 5m
[ $fail -eq 0 ] && echo "win-inputs.sh: ok"
exit $fail
