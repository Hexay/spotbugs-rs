#!/usr/bin/env bash
# Fills the cache of the original's results for the jars in a list, for a later parity-all.sh.
# Usage: tools/record-java.sh <file with one jar per line> <spotbugs args...>
set -u
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
jars="$1"
shift
export EXPECTED_ONLY=1 ORACLE_HEAP="${ORACLE_HEAP:-640m}" PARITY_OUT="$root/target/recorded"
count=0
while IFS= read -r jar; do
  bash "$root/tools/parity.sh" "$@" "$jar" >/dev/null </dev/null || echo "FAIL $jar"
  count=$((count + 1))
done <"$jars"
echo "$count jars recorded"
