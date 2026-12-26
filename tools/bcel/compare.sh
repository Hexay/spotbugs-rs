#!/usr/bin/env bash
# Runs BCEL and the port's version of it on every class of some jars and compares what they print.
# Usage: tools/bcel/compare.sh <label> <jar>...
# Needs JAVA_HOME, and `cargo build --example bcel_check` first.
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
root="$(cygpath -m "$root" 2>/dev/null || echo "$root")"
oracle_dir="${ORACLE_DIR:-$root/oracle}"
source "$root/tools/one-jvm.sh"
lib="$oracle_dir/spotbugs-4.10.5/lib"
out="$root/target/bcel"
separator=:
[ -z "${WINDIR:-}" ] || separator=";"
label="$1"
shift
mkdir -p "$out"
cp="$(printf "%s$separator" "$out" "$lib"/{bcel-6.13.0,commons-lang3-3.21.0,commons-io-2.22.0}.jar)"
[ -f "$out/Driver.class" ] ||
  one_jvm "$JAVA_HOME/bin/javac" -J-Xmx200m -cp "$cp" -d "$out" "$root/tools/bcel/Driver.java"
one_jvm "$JAVA_HOME/bin/java" -Xmx300m -XX:-OmitStackTraceInFastThrow -cp "$cp" Driver "$@" >"$out/$label.java.txt"
"$root/target/debug/examples/bcel_check" "$@" >"$out/$label.rust.txt"
echo "$label: $(grep -c ': fine$' "$out/$label.java.txt") fine, $(grep -c ': io=' "$out/$label.java.txt") failures"
if cmp "$out/$label.java.txt" "$out/$label.rust.txt"; then
  echo SAME
else
  diff -a "$out/$label.java.txt" "$out/$label.rust.txt" | head -40
fi
