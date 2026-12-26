#!/usr/bin/env bash
# Compares how both programs report damaged classes, see tools/damage-classes.py.
# Prints the number of differing lines per stream, and the first of them.
# Usage: tools/parity-damaged.sh [regex for the names of the jars] [lines to show]
set -u
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
source="$root/oracle/spotbugs-4.10.5/lib/jaxen-2.0.6.jar"
wanted="${1:-.}"
shown="${2:-20}"
out="$root/target/damaged"
mkdir -p "$out"
source "$root/tools/python.sh"

for kind in cut constant body code; do
  for seed in 1; do
    name="$kind-$seed"
    [[ "$name" =~ $wanted ]] || continue
    jar="$out/$name.jar"
    [ -f "$jar" ] || python3_ "$root/tools/damage-classes.py" "$kind" 6 "$seed" "$source" "$jar" >"$out/$name.txt"
    actual="$root/target/parity-damaged-$name"
    result="$(PARITY_OUT="$actual" LINES_SHOWN=0 bash "$root/tools/parity.sh" -textui -low "$jar")" &&
      { echo "PASS $name"; continue; }
    echo "FAIL $name: $(echo "$result" | grep -E '^(MATCH|DIFF)' | tr -s ' \n' ' ')"
    expected="$(EXPECTED_ONLY=1 bash "$root/tools/parity.sh" -textui -low "$jar" | tail -1)"
    for stream in stdout stderr; do
      diff "$actual/actual/$stream" "$expected/$stream" >"$actual/$stream.diff"
      echo "  $stream: $(grep -c '^<' "$actual/$stream.diff") extra, $(grep -c '^>' "$actual/$stream.diff") missing"
      grep '^[<>]' "$actual/$stream.diff" | grep -vE '^. {6}At ' | cut -c1-200 | head -n "$shown"
    done
  done
done
