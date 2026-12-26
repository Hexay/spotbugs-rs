#!/usr/bin/env bash
# Builds target/jar/spotbugs.jar: the original with the port in it, for Maven, Gradle, Ant and
# whatever else starts SpotBugs with java. See java/edu/umd/cs/findbugs/NativePort.java.
# Usage: tools/build-jar.sh [<system>=<executable>...]   (needs JAVA_HOME)
# A system is os.name-os.arch of Java, such as linux-amd64. Without arguments the jar gets the
# executable in target/release, for this system.
set -eu
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
root="$(cygpath -m "$root" 2>/dev/null || echo "$root")"
lib="${ORACLE_DIR:-$root/oracle}/spotbugs-4.10.5/lib"
out="$root/target/jar"
separator=:
case "$(uname -s)" in MINGW* | MSYS*) separator=\; ;; esac
if [ $# = 0 ]; then
  case "$(uname -s)-$(uname -m)" in
    MINGW* | MSYS*) set -- "windows-amd64=$root/target/release/spotbugs.exe" ;;
    Darwin-arm64) set -- "mac os x-aarch64=$root/target/release/spotbugs" ;;
    Darwin-*) set -- "mac os x-x86_64=$root/target/release/spotbugs" ;;
    *-x86_64) set -- "linux-amd64=$root/target/release/spotbugs" ;;
    *) set -- "linux-$(uname -m)=$root/target/release/spotbugs" ;;
  esac
fi
mkdir -p "$out/classes"
path="$lib/asm-9.11.jar$separator$lib/spotbugs.jar"
"$JAVA_HOME/bin/javac" --release 11 -cp "$path" -d "$out/classes" \
  "$root/java/BuildJar.java" "$root/java/edu/umd/cs/findbugs/NativePort.java"
"$JAVA_HOME/bin/java" -Xmx256m -cp "$out/classes$separator$path" BuildJar "$lib/spotbugs.jar" \
  "$out/classes" "$out/spotbugs.jar" "$@"
echo "$out/spotbugs.jar"
