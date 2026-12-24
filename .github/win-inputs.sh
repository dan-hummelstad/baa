#!/usr/bin/env bash
# What a chromium-win.yml run was asked for, as mode=, base_run= and budget_minutes= lines,
# or a failure: the three go into commands and artifact names.
#   win-inputs.sh <mode> <base_run> <budget_minutes>
set -eu
mode=$1 base=$2 budget=$3
[[ $mode =~ ^(check|dev|release)$ && $base =~ ^([0-9]*|none)$ && $budget =~ ^[0-9]*$ ]] || {
  echo "::error::mode is check, dev or release; base_run a run id or none; budget_minutes a number" >&2
  exit 1
}
printf 'mode=%s\nbase_run=%s\nbudget_minutes=%s\n' "$mode" "$base" "$budget"
