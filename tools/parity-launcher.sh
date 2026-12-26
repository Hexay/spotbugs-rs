#!/usr/bin/env bash
# Compares the port with the script bin/spotbugs, whose own options the jar does not know.
# Usage: tools/parity-launcher.sh
set -u
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
oracle_dir="$root/oracle"
. "$root/tools/one-jvm.sh"
port="${PORT:-$root/target/release/spotbugs.exe}"
home="$oracle_dir/spotbugs-4.10.5"
jar="$(cygpath -m "$home/lib/slf4j-api-2.0.20.jar")"
out="$root/target/parity-launcher"
mkdir -p "$out"
failed=0

compare() {
  one_jvm bash "$home/bin/spotbugs" "$@" >"$out/expected.txt" 2>"$out/expected-err.txt" </dev/null
  local expected=$?
  "$port" "$@" >"$out/actual.txt" 2>"$out/actual-err.txt" </dev/null
  local actual=$?
  if [ $expected = $actual ] && cmp -s "$out/expected.txt" "$out/actual.txt" &&
    cmp -s "$out/expected-err.txt" "$out/actual-err.txt"; then
    echo "PASS $*"
    return
  fi
  failed=1
  echo "FAIL $* (exit $expected, $actual)"
  diff "$out/expected.txt" "$out/actual.txt" | head -5
  diff "$out/expected-err.txt" "$out/actual-err.txt" | head -5
}

compare -textui -maxHeap 640 -low "$jar"
compare -maxHeap 640 -textui -low "$jar"
compare -low -textui -maxHeap 640 "$jar"
compare -textui -low "$jar" -maxHeap 640
compare -textui -maxHeap 640 -jvmArgs -Xss2m -ea -low "$jar"
compare -textui -maxHeap 640 -property findbugs.unknown=1 -Dsome.thing=2 -low "$jar"
compare -textui -maxHeap 640 -javahome "$(cygpath -m "$JAVA_HOME")" -low "$jar"
compare -property findbugs.launchUI=textui -maxHeap 640 -low "$jar"
compare -version
compare -help
exit $failed
