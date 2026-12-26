#!/usr/bin/env bash
# Runs the SpotBugs plugin of Maven with the original jar and with target/jar/spotbugs.jar, and
# compares the reports. Usage: tools/parity-maven.sh <mvn> [arguments for it, such as -o]
# It has its own local repository, target/maven-repository, and downloads into it the first time.
set -u
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
root="$(cygpath -m "$root" 2>/dev/null || echo "$root")"
. "$root/tools/mask.sh"
maven="$1"
shift
out="$root/target/parity-maven"
repository="$root/target/maven-repository"
jar="$repository/com/github/spotbugs/spotbugs/4.10.5/spotbugs-4.10.5.jar"
original="$root/oracle/spotbugs-4.10.5/lib/spotbugs.jar"
rm -rf "$out"
mkdir -p "$out/project"
native_root="$root" written="$out/written"
cp "$root/tests/maven/pom.xml" "$out/project"
cp -r "$root/tests/gradle/src" "$out/project/src"
[ ! -f "$jar" ] || cp "$original" "$jar"
failed=0
for kind in original patched; do
  [ $kind = original ] || cp "$root/target/jar/spotbugs.jar" "$jar"
  started_ms="$(date +%s)000"
  "$maven" -B -f "$out/project/pom.xml" "-Dmaven.repo.local=$repository" "$@" clean compile spotbugs:spotbugs \
    >"$out/$kind.log" 2>&1
  echo "$kind: exit code $?, $(grep -c 'spotbugs-rs: run by the port' "$out/$kind.log") run by the port"
  mkdir -p "$out/$kind"
  for report in "$out"/project/target/spotbugs*; do
    [ -f "$report" ] || continue
    # The plugin writes the XML again, with other quotes and without line breaks.
    sed -b -e "s/'/\"/g" -e 's/></>\n</g' "$report" >"$out/report"
    mask "$out/report" >"$out/$kind/$(basename "$report")"
  done
done
cp "$original" "$jar"
[ -f "$out/original/spotbugsXml.xml" ] || { echo "no reports, see $out/original.log"; exit 2; }
for report in "$out"/original/*; do
  name="$(basename "$report")"
  if cmp -s "$report" "$out/patched/$name"; then echo "PASS $name"; continue; fi
  failed=1
  echo "FAIL $name"
  diff -a "$report" "$out/patched/$name" | cut -c1-200 | head -10
done
exit $failed
