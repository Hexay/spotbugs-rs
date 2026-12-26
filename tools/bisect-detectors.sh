#!/usr/bin/env bash
# Finds a small set of detectors that, together with the given ones, makes a text appear in the
# -xml:withMessages report, such as '<BugInstance type="X"' or part of a message.
# Usage: tools/bisect-detectors.sh oracle|port <text> <jar> <kept detector,...> <candidate,...>
# Expects that the text appears with all candidates and not without them.
set -u
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
oracle_dir="${ORACLE_DIR:-$root/oracle}"
source "$root/tools/one-jvm.sh"
program="$1" text="$2" jar="$3" kept="$4"
IFS=, read -ra candidates <<<"$5"

analyze() {
  local arguments=(-textui -low -visitors "$1" -xml:withMessages "$jar")
  if [ "$program" = oracle ]; then
    one_jvm java -Xmx1g -jar "$oracle_dir/spotbugs-4.10.5/lib/spotbugs.jar" "${arguments[@]}"
  else
    "${PORT:-$root/target/release/spotbugs}" "${arguments[@]}"
  fi 2>/dev/null
}
appears() { analyze "$(IFS=,; echo "$*")" | grep -F -- "$text" >/dev/null; }

if appears "$kept"; then echo "appears with $kept alone"; exit; fi
if ! appears "$kept" "${candidates[@]}"; then echo "does not appear at all"; exit 1; fi
size=$(((${#candidates[@]} + 1) / 2))
while :; do
  start=0
  while [ "$start" -lt "${#candidates[@]}" ]; do
    rest=("${candidates[@]:0:start}" "${candidates[@]:start+size}")
    if appears "$kept" ${rest[@]+"${rest[@]}"}; then
      candidates=(${rest[@]+"${rest[@]}"})
      echo "still appears with ${#candidates[@]}"
    else
      start=$((start + size))
    fi
  done
  [ "$size" -gt 1 ] || break
  size=$(((size + 1) / 2))
done
echo "needed: ${candidates[*]}"
