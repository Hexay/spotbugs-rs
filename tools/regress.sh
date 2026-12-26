#!/usr/bin/env bash
# Repeats the comparisons that a change to shared code can break, and prints a line for each.
# The results of Java are cached, so this only takes the time of the port once they exist.
# Usage: tools/regress.sh [first and last number of the corpus files, see target/corpus-<n>.txt]
# RESUME=1 leaves out what a stopped run has finished, and goes on with its copy of the port.
set -u
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
out="$root/target/regress"
mkdir -p "$out"
export ORACLE_HEAP="${ORACLE_HEAP:-640m}"
# parity-cases.sh takes the port from here, so that it can be rebuilt in the meantime.
export PORT="$out/spotbugs.exe"
if [ -z "${RESUME:-}" ]; then
  rm -f "$out"/*.done
  cp "$root/target/release/spotbugs.exe" "$PORT" || exit 2
fi

# step <name> <command...>
step() {
  local name="$1"
  shift
  [ -e "$out/$name.done" ] && return
  PARITY_OUT="$out/$name" bash "$@" >"$out/$name.log" 2>&1
  touch "$out/$name.done"
  echo "== $name: $(tail -1 "$out/$name.log" | cut -c1-100)"
  grep '^FAIL' "$out/$name.log" | cut -c1-150 | head -8
}

all() { step "$1" "$root/tools/parity-all.sh" "${@:2}"; }

all standard-text -textui -low
all standard-xml -textui -low -xml:withMessages
for number in $(seq "${1:-1}" "${2:-3}"); do
  export JARS="$root/target/corpus-$number.txt"
  all "corpus-$number-text" -textui -low
  all "corpus-$number-xml" -textui -low -xml:withMessages
done
unset JARS
for cases in "$root"/tests/cli/*.cases; do
  step "$(basename "$cases" .cases)" "$root/tools/parity-cases.sh" "$cases"
done
