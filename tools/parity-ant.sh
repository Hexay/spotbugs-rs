#!/usr/bin/env bash
# Runs the Ant task of SpotBugs on the test-case classes of tests/gradle with the original jar and
# with target/jar/spotbugs.jar, and compares the reports and what Ant prints.
# Run tools/parity-jar.sh first, which makes the two installations. Usage: tools/parity-ant.sh
# Needs JAVA_HOME. Downloads Ant into target/ant the first time.
set -u
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
root="$(cygpath -m "$root" 2>/dev/null || echo "$root")"
. "$root/tools/mask.sh"
out="$root/target/parity-ant"
version=1.10.15
separator=:
case "$(uname -s)" in MINGW* | MSYS*) separator=\; ;; esac
rm -rf "$out"
mkdir -p "$out/classes" "$root/target/ant"
native_root="$root" written="$out/written"
for name in ant ant-launcher; do
  jar="$root/target/ant/$name.jar"
  [ -f "$jar" ] || curl -sSf -o "$jar" \
    "https://repo.maven.apache.org/maven2/org/apache/ant/$name/$version/$name-$version.jar" || exit 2
done
"$JAVA_HOME/bin/javac" -g --release 11 -d "$out/classes" \
  "$root/tests/gradle/src/main/java/example/Example.java" || exit 2
for kind in original patched; do
  mkdir -p "$out/$kind" "$out/written"
  started_ms="$(date +%s)000"
  "$JAVA_HOME/bin/java" -Xmx256m -cp "$root/target/ant/ant.jar$separator$root/target/ant/ant-launcher.jar" \
    org.apache.tools.ant.Main -f "$root/tests/ant/build.xml" "-Dhome=$root/target/parity-jar/$kind/home" \
    "-Dclasses=$out/classes" "-Dsources=$root/tests/gradle/src/main/java" "-Dout=$out/written" >"$out/$kind.log" 2>&1
  echo "$kind: exit code $?, $(grep -c 'spotbugs-rs: run by the port' "$out/$kind.log") run by the port"
  grep -vE 'spotbugs-rs: run by|^Total time' "$out/$kind.log" >"$out/written/log"
  for report in "$out"/written/*; do
    mask "$report" | sed -b "s|parity-jar/$kind/|parity-jar/|g; s|parity-jar\\\\$kind\\\\|parity-jar\\\\|g" \
      >"$out/$kind/$(basename "$report")"
  done
  rm -rf "$out/written"
done
[ -f "$out/original/report.xml" ] || { echo "no reports, see $out/original.log"; exit 2; }
failed=0
for report in "$out"/original/*; do
  name="$(basename "$report")"
  if cmp -s "$report" "$out/patched/$name"; then echo "PASS $name ($(wc -c <"$report") bytes)"; continue; fi
  failed=1
  echo "FAIL $name"
  diff -a "$report" "$out/patched/$name" | cut -c1-200 | head -10
done
exit $failed
