#!/usr/bin/env bash
# The comparisons of .github/workflows/ci.yml. Usage: tools/parity-ci.sh [name...]
# `text` and `xml` stand for these reports about all jars of the original and its test cases, any
# other name for the command lines in tests/cli/<name>.cases. Without names it does everything.
# Needs tools/fetch-oracle.sh, JDK 11 and memory for several JVMs.
set -u
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
export root out="$root/target/parity-ci" MANY_JVMS=1 JOBS=3
rm -rf "$out"
mkdir -p "$out"

step() {
  local name="$1"
  case "$name" in
    text) set -- parity-all.sh -textui -low ;;
    xml) set -- parity-all.sh -textui -low -xml:withMessages ;;
    *) set -- parity-cases.sh "$root/tests/cli/$name.cases" ;;
  esac
  PARITY_OUT="$out/$name" bash "$root/tools/$1" "${@:2}" >"$out/$name.log" 2>&1
  echo "$name: $(tail -1 "$out/$name.log")"
}
export -f step

names=("$@")
if [ $# = 0 ]; then
  names=(text xml)
  for cases in "$root"/tests/cli/*.cases; do names+=("$(basename "$cases" .cases)"); done
  # For another JDK, see its first lines.
  names=("${names[@]/#newer-jdk/}")
fi
printf '%s\n' "${names[@]}" | grep . | xargs -P 3 -I{} bash -c 'step {}'

logs="$(ls "$out"/*.log)"
unfinished="$(grep -LE '^[0-9]+ passed' $logs)"
[ -z "$unfinished" ] || tail -n 20 $unfinished
# print-configuration shows where the original is installed, and the port runs from elsewhere.
failures="$(grep -hE '^FAIL ' $logs | grep -cvx 'FAIL print-configuration')"
grep -h -A24 '^FAIL' $logs | cut -c1-240 | head -400
echo "$failures unexpected failures"
[ "$failures" = 0 ] && [ -z "$unfinished" ]
