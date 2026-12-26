#!/usr/bin/env bash
# Runs tools/parity.sh over SpotBugs' own test cases and every jar shipped with the oracle.
# Prints one line per jar, with the first differences of any mismatch, then the bug types that
# occurred: a detector that never fired has not been tested. ORDER means that only an order differs
# that depends on the JVM, see tools/hash-order.py.
# Usage: tools/parity-all.sh <spotbugs args...>, where PORTED stands for all ported detectors
# except TestingGround and CheckCalls, which print much about every call or instruction, and
# ViewCFG, which prints the random name of a directory that it leaves behind.
#   tools/parity-all.sh -textui -low -visitors PORTED -xml:withMessages
# JARS=<file> runs over the jars listed in that file instead, one path per line.
# JOBS=<n> sets how many jars are compared at the same time; there is only ever one JVM.
# Needs oracle/testcases/testcases.jar, see tools/build-testcases.sh
set -u
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

# With --one it compares a single jar, for those that parity-all.py does not find equal.
if [ "${1:-}" = --one ]; then
  jar="$2"
  shift 2
  export PARITY_OUT="$PARITY_OUT/jobs/$(basename "$jar")-$$"
  mkdir -p "$PARITY_OUT"
  native="$(cygpath -m "$jar" 2>/dev/null || echo "$jar")"
  result="$(LINES_SHOWN=8 bash "$root/tools/parity.sh" "$@" "$native")"
  case $? in
    0) report="PASS $(basename "$jar")" ;;
    3) report="ORDER $(basename "$jar")" ;;
    *) report="FAIL $(basename "$jar")
$(echo "$result" | sed 's/^/     /')" ;;
  esac
  grep -oE '<BugInstance type="[A-Za-z0-9_]+"' "$PARITY_OUT/actual/stdout" | cut -d'"' -f2 >"$PARITY_OUT/kinds"
  rm -rf "$PARITY_OUT/actual"
  # In one piece, because others print at the same time.
  printf '%s\n' "$report"
  exit 0
fi

oracle="${ORACLE_DIR:-$root/oracle}"
ported="$(grep -oE '"[A-Z][A-Za-z0-9]+"' "$root/src/detect/registry.rs" | tr -d '"' | grep -vxE 'TestingGround|CheckCalls|ViewCFG' | paste -sd,)"
args=()
for arg in "$@"; do args+=("${arg/#PORTED/$ported}"); done

export PARITY_OUT="${PARITY_OUT:-$root/target/parity}"
rm -rf "$PARITY_OUT/jobs" "$PARITY_OUT/times"
mkdir -p "$PARITY_OUT/jobs"
# A copy, so that the port can be rebuilt in the meantime.
tested="${PORT:-$root/target/release/spotbugs}"
export PORT="$PARITY_OUT/spotbugs.exe"
cp "$tested" "$PORT" || exit 2
if [ -n "${JARS:-}" ]; then
  mapfile -t jars <"$JARS"
else
  jars=("$oracle/testcases/testcases.jar" "$oracle"/spotbugs-4.10.5/lib/*.jar)
fi
native() { cygpath -m "$1" 2>/dev/null || echo "$1"; }
printf '%s\n' "${jars[@]//$'\r'/}" | { cygpath -m -f - 2>/dev/null || cat; } >"$PARITY_OUT/jars"
export BASH_PROGRAM="$(native "$BASH")"
# The arguments are for Windows programs already; Git Bash must not take them for paths.
source "$root/tools/python.sh"
MSYS2_ARG_CONV_EXCL='*' python3_ "$(native "$root/tools/parity-all.py")" "$(native "$root")" \
  "$(native "$oracle")" "$(native "$PARITY_OUT")" "$(native "$PORT")" "${JOBS:-6}" \
  "$(native "$PARITY_OUT/jars")" "${args[@]}"
