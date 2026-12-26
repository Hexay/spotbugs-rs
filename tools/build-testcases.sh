#!/usr/bin/env bash
# Compiles the upstream SpotBugs test cases to oracle/testcases/testcases.jar without Gradle.
# Sources that need libraries we do not have are left out. Targets Java 8, so that the compiler
# generates `access$` methods. Needs a JDK 11 in JAVA_HOME.
set -u
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
root="$(cygpath -m "$root" 2>/dev/null || echo "$root")"
out="$root/oracle/testcases"
bin="$JAVA_HOME/bin"
separator=":"
[ -n "${WINDIR:-}" ] && separator=";"
class_path="$(ls "$root"/oracle/spotbugs-4.10.5/lib/*.jar | paste -sd"$separator")"

mkdir -p "$out"
find "$root"/upstream/spotbugsTestCases/src/{java,fakeAnnotations,fakeLibraries} \
  -name '*.java' ! -name module-info.java >"$out/sources.txt"

while true; do
  rm -rf "$out/classes"
  mkdir "$out/classes"
  "$bin/javac" -J-Xmx900m --release 8 -g -nowarn -proc:none -encoding UTF-8 -Xmaxerrs 5000 \
    -cp "$class_path" -d "$out/classes" "@$out/sources.txt" >"$out/javac.log" 2>&1 && break
  grep -oE '^.*\.java:[0-9]+: error:' "$out/javac.log" | sed -E 's/:[0-9]+: error:$//' \
    | tr '\\' '/' | sort -u >"$out/bad.txt"
  if [ ! -s "$out/bad.txt" ]; then
    tail -5 "$out/javac.log"
    exit 1
  fi
  echo "leaving out $(wc -l <"$out/bad.txt") sources"
  grep -vxFf "$out/bad.txt" "$out/sources.txt" >"$out/remaining.txt"
  mv "$out/remaining.txt" "$out/sources.txt"
done
"$bin/jar" --create --file "$out/testcases.jar" -C "$out/classes" .
echo "compiled $(wc -l <"$out/sources.txt") sources"
