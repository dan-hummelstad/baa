#!/usr/bin/env bash
# Offline test of win-inputs.sh.
set -u
cd "$(dirname "$0")" || exit
fail=0
says() { # want args...
  local want=$1; shift
  got=$(./win-inputs.sh "$@" 2>/dev/null | tr '\n' ' ')
  [ "$got" = "$want" ] || { echo "FAIL: $* said '$got', not '$want'"; fail=1; }
}
says 'mode=check base_run= budget_minutes= ' push engine-win/check-1
says 'mode=dev base_run=20401234567 budget_minutes= ' push engine-win/dev-2-base20401234567
says 'mode=release base_run=none budget_minutes=20 ' push engine-win/release-x-basenone-min20
says 'mode=dev base_run= budget_minutes=5 ' push engine-win/dev-3-min5
says '' push engine-win/dev
says '' push engine-win/devel-1
says '' push feat/windows-build
says '' push main
says '' push 'engine-win/dev-1-base12x'
says 'mode=release base_run=12 budget_minutes= ' workflow_dispatch release 12 ''
says 'mode=dev base_run= budget_minutes=20 ' workflow_dispatch dev '' 20
says '' workflow_dispatch prod '' ''
says '' workflow_dispatch dev $'1\nx=1' ''
[ $fail -eq 0 ] && echo "win-inputs.sh: ok"
exit $fail
