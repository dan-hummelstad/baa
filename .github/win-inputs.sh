#!/usr/bin/env bash
# What a chromium-win.yml run was asked for, as mode=, base_run= and budget_minutes= lines.
#   win-inputs.sh workflow_dispatch <mode> <base_run> <budget_minutes>
#   win-inputs.sh push <branch>
# A branch says it in its name: engine-win/<mode>-<anything>[-base<run id>|-basenone][-min<n>],
# e.g. engine-win/check-1, engine-win/dev-2-base20401234567, engine-win/dev-3-min20.
set -eu
if [ "$1" = push ]; then
  [[ $2 =~ ^engine-win/(check|dev|release)-[a-z0-9]+(-base([0-9]+|none))?(-min([0-9]+))?$ ]] || {
    echo "::error::the branch $2 does not say what to build: engine-win/<check|dev|release>-<name>[-base<run>][-min<n>]" >&2
    exit 1
  }
  mode=${BASH_REMATCH[1]} base=${BASH_REMATCH[3]} budget=${BASH_REMATCH[5]}
else
  mode=$2 base=$3 budget=$4
  [[ $mode =~ ^(check|dev|release)$ && $base =~ ^([0-9]*|none)$ && $budget =~ ^[0-9]*$ ]] || {
    echo "::error::mode is check, dev or release; base_run a run id or none; budget_minutes a number" >&2
    exit 1
  }
fi
printf 'mode=%s\nbase_run=%s\nbudget_minutes=%s\n' "$mode" "$base" "$budget"
