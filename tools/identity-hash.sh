#!/usr/bin/env bash
# Shows whether a report of Java depends on identity hash codes: runs it with several ways to make
# them, and prints how many lines differ from the recorded report.
# Usage: tools/identity-hash.sh <spotbugs args...>
set -u
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
oracle_dir="$root/oracle"
. "$root/tools/one-jvm.sh"
expected="$(EXPECTED_ONLY=1 bash "$root/tools/parity.sh" "$@" | tail -1)"
out="$root/target/identity-hash"
mkdir -p "$out"
# 5 is the default. 2 makes all of them equal, which takes forever.
for mode in 5 0 1; do
  one_jvm java "-Xmx${ORACLE_HEAP:-640m}" -XX:+UnlockExperimentalVMOptions "-XX:hashCode=$mode" \
    -jar "$oracle_dir/spotbugs-4.10.5/lib/spotbugs.jar" "$@" >"$out/$mode.txt" 2>/dev/null </dev/null
  echo "mode $mode: $(diff "$expected/stdout" "$out/$mode.txt" | grep -c '^[<>]') lines differ"
done
