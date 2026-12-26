#!/usr/bin/env bash
# Summarizes which logged errors differ for a damaged jar, after tools/parity-damaged.sh.
# Usage: tools/error-diff.sh <name of the jar, like cut-1> [lines of stdout to show]
set -u
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
jar="$root/target/damaged/$1.jar"
expected="$(EXPECTED_ONLY=1 bash "$root/tools/parity.sh" -textui -low "$jar" | tail -1)"
actual="$root/target/parity-damaged-$1/actual"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

messages() { grep -E '^  [A-Z]' "$1" | sed 's/edu.umd.cs.findbugs.detect.//' | sort; }
summary() {
  awk '{print $2 == "analyzing" ? $NF : $1" "$2" "$3}' | sort | uniq -c | sort -rn | head -40 | column -c 170
}

messages "$expected/stderr" >"$work/java"
messages "$actual/stderr" >"$work/port"
echo "== $1: $(wc -l <"$work/java") messages, $(comm -23 "$work/java" "$work/port" | wc -l) only in Java, $(comm -13 "$work/java" "$work/port" | wc -l) only in the port"
echo "-- only in the port"; comm -13 "$work/java" "$work/port" | summary
echo "-- only in Java"; comm -23 "$work/java" "$work/port" | summary
echo "-- stdout"; diff "$actual/stdout" "$expected/stdout" | cut -c1-170 | head -n "${2:-20}"
