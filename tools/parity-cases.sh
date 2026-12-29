#!/usr/bin/env bash
# Runs tools/parity.sh for the command lines in a file such as tests/cli/output.cases.
# Usage: tools/parity-cases.sh <file> [regex for the names of the cases to run]
# A line is `name: arguments`, optionally followed by ` < file` for the standard input. Arguments
# are separated by single blanks; %20 stands for a blank inside one. LIB, TESTCASES and FILES
# stand for the oracle's jars, SpotBugs' test cases and tests/cli/files, SOURCES for the sources
# of the test cases, VISITORS for some detectors that find much, JDK_HOME for the directory of the
# JDK. EXPECTED_ONLY=1 only fills the cache.
set -u
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
oracle="${ORACLE_DIR:-$root/oracle}"
visitors=FindFloatMath,FindFloatEquality,StringConcatenation,FindSelfComparison,MutableLock,FindUselessControlFlow,URLProblems,NumberConstructor
jdk="${JDK:-${JAVA_HOME:-}}"
jdk="$(cygpath -m "$jdk" 2>/dev/null || echo "$jdk")"

expand() {
  sed -e "s|JDK_HOME|${jdk// /%20}|g" \
    -e "s|VISITORS|$visitors|g" -e "s|LIB|$oracle/spotbugs-4.10.5/lib|g" \
    -e "s|SOURCES|$(dirname "$oracle")/upstream/spotbugsTestCases/src/java|g" \
    -e "s|TESTCASES|$oracle/testcases|g" -e"s|FILES|@ROOT@/tests/cli/files|g" <<<"$1"
}

passed=0
reordered=0
failed=0
while IFS= read -r line; do
  case "$line" in '' | '#'*) continue ;; esac
  name="${line%%: *}"
  [[ "$name" =~ ${2:-.} ]] || continue
  command="$(expand "${line#*: }")"
  stdin=
  case "$command" in *' < '*) stdin="${command##* < }" command="${command% < *}" ;; esac
  IFS=' ' read -r -a args <<<"$command"
  result="$(STDIN_FILE="${stdin//@ROOT@/$root}" bash "$root/tools/parity.sh" "${args[@]//%20/ }")"
  status=$?
  if [ "$status" -eq 0 ]; then
    [ -z "${EXPECTED_ONLY:-}" ] || echo "$name $result"
    passed=$((passed + 1))
  elif [ "$status" -eq 3 ]; then
    echo "ORDER $name"
    reordered=$((reordered + 1))
  else
    echo "FAIL $name"
    echo "$result" | sed 's/^/     /'
    failed=$((failed + 1))
  fi
done <"$1"
echo "$passed passed, $reordered with only a hash order that differs, $failed failed"
[ "$failed" -eq 0 ]
