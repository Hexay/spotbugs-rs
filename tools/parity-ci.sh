#!/usr/bin/env bash
# The comparisons of .github/workflows/ci.yml: all jars of the original and its test cases, as text
# and as XML, and the command lines in tests/cli. Usage: tools/parity-ci.sh [jobs at the same time]
# Needs tools/fetch-oracle.sh and JDK 11.
set -u
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
export root out="$root/target/parity-ci" MANY_JVMS=1 JOBS=2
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

# newer-jdk is for another JDK, see its first lines.
names=(text xml)
for cases in "$root"/tests/cli/*.cases; do names+=("$(basename "$cases" .cases)"); done
printf '%s\n' "${names[@]}" | grep -vx newer-jdk | xargs -P "${1:-3}" -I{} bash -c 'step {}'

# It prints where the original is installed, and the port runs from elsewhere.
failures="$(grep -h '^FAIL ' "$out"/*.log | wc -l)"
expected="$(grep -hx 'FAIL print-configuration' "$out"/*.log | wc -l)"
grep -h -A24 '^FAIL' "$out"/*.log | cut -c1-240 | head -400
echo "$((failures - expected)) unexpected failures"
[ "$failures" -eq "$expected" ] && [ "$(grep -lE '[0-9]+ passed' "$out"/*.log | wc -l)" -eq "$((${#names[@]} - 1))" ]
