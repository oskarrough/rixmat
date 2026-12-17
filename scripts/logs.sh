#!/usr/bin/env bash
set -euo pipefail
root=${RIXMAX_OBS_DIR:-${XDG_DATA_HOME:-$HOME/.local/share}/rixmax}
log=$root/logs/events.jsonl
shopt -s nullglob
case ${1:-} in
  crashes) files=("$root"/crashes/crash-*.json);;
  tail) exec tail -n 20 -F -- "$log" | jq --unbuffered -c .;;
  errors|slow|summary)
    files=()
    for f in "$log".2 "$log".1 "$log"; do
      if [[ -f $f ]]; then files+=("$f"); fi
    done;;
  *) echo 'Usage: logs.sh errors | slow [ms] | crashes | tail | summary' >&2; exit 2;;
esac
((${#files[@]})) || exit 0
case $1 in
  crashes) jq -c . "${files[@]}";;
  errors) jq -c 'select(.lvl=="ERROR")' "${files[@]}";;
  slow) jq -c --argjson limit "${2:-100}" 'select(.ms >= $limit)' "${files[@]}";;
  summary) jq -c 'select(.cat=="perf" and .msg=="summary")' "${files[@]}";;
esac
