#!/usr/bin/env bash
# Runs the SpotBugs plugin of Gradle on tests/gradle with the original jar and with
# target/jar/spotbugs.jar, and compares the reports. Run tools/parity-jar.sh first, which makes the
# two installations. Usage: tools/parity-gradle.sh <gradle> [arguments for it, such as --offline]
# JAVA_HOME is a JDK that Gradle supports.
set -u
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
root="$(cygpath -m "$root" 2>/dev/null || echo "$root")"
. "$root/tools/mask.sh"
gradle="$1"
shift
out="$root/target/parity-gradle"
rm -rf "$out"
mkdir -p "$out"
native_root="$root" written="$out/written"
cp -r "$root/tests/gradle" "$out/project"
failed=0
for kind in original patched; do
  started_ms="$(date +%s)000"
  "$gradle" -p "$out/project" "-Plib=$root/target/parity-jar/$kind/home/lib" --no-daemon --console=plain \
    "-Dorg.gradle.jvmargs=-Xmx512m" "$@" spotbugsMain --rerun-tasks >"$out/$kind.log" 2>&1
  echo "$kind: exit code $?, $(grep -c '^spotbugs-rs: run by the port' "$out/$kind.log") run by the port"
  mkdir -p "$out/$kind"
  for report in "$out"/project/build/reports/spotbugs/*; do
    mask "$report" | sed -b "s|parity-jar/$kind/|parity-jar/|g" >"$out/$kind/$(basename "$report")"
  done
done
[ -f "$out/original/main.xml" ] || { echo "no reports, see $out/original.log"; exit 2; }
for report in "$out"/original/*; do
  name="$(basename "$report")"
  if cmp -s "$report" "$out/patched/$name"; then echo "PASS $name"; continue; fi
  failed=1
  echo "FAIL $name"
  diff -a "$report" "$out/patched/$name" | cut -c1-200 | head -10
done
exit $failed
