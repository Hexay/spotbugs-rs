#!/usr/bin/env bash
# Compiles tests/validators into target/validators and compares what both programs say about it.
# JDK is the home of the JDK. Any arguments are given to javac.
set -eu
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
native_root="$(cygpath -m "$root" 2>/dev/null || echo "$root")"
oracle_dir="${ORACLE_DIR:-$native_root/oracle}"
classes="$native_root/target/validators"
rm -rf "$classes"
mkdir -p "$classes"
"$JDK/bin/javac" -J-Xmx128m -encoding UTF-8 -nowarn "$@" \
  -cp "$oracle_dir/spotbugs-4.10.5/lib/jsr305-3.0.2.jar" \
  -d "$classes" "$native_root"/tests/validators/*.java
# Reports have the time of the newest file, and the cache does not know when that changes.
find "$classes" -type f -exec touch -d 2024-01-01T00:00:00Z {} +
exec bash "$root/tools/parity.sh" -textui -low -visitors CheckTypeQualifiers -xml:withMessages "$classes"
