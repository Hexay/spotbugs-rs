#!/usr/bin/env bash
# Compares the simulated operand stack after every instruction with that of Java SpotBugs.
# Usage: tools/trace-parity.sh <detector> <jar>. The detector must be ported.
set -u
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
oracle_dir="${ORACLE_DIR:-$root/oracle}"
out="$root/target/trace"
mkdir -p "$out" "$oracle_dir/cache"
source "$root/tools/one-jvm.sh"
args=(-textui -low -visitors "$1" -xml "$2")

# String constants may contain line breaks, so lines that are not a trace line are dropped.
one_jvm java "-Xmx${ORACLE_HEAP:-1g}" -Dfile.encoding=UTF-8 -Docstack.debug=true \
  -jar "$oracle_dir/spotbugs-4.10.5/lib/spotbugs.jar" "${args[@]}" 2>"$out/java.stderr" |
  LC_ALL=C sed -nE -e 's/\r$//' -e '/^ --- ./p' \
    -e 's/^( *[0-9]+:) +[a-z0-9_]+ (\[<|\[\]|TOP)/\1 \2/p' >"$out/java"
SPOTBUGS_STACK_TRACE=1 "$root/target/release/spotbugs" "${args[@]}" 2>"$out/port.stderr" |
  LC_ALL=C sed -nE -e 's/\r$//' -e '/^ --- ./p' -e '/^ *[0-9]+: (\[<|\[\]|TOP)/p' >"$out/port"

wc -l "$out/java" "$out/port" | head -2
if cmp -s "$out/java" "$out/port"; then
  echo "TRACES MATCH"
  exit 0
fi
line="$(cmp "$out/java" "$out/port" | sed -E 's/.*line ([0-9]+).*/\1/')"
echo "FIRST DIFFERENCE at line $line, in $(head -"$line" "$out/java" | grep '^ --- ' | tail -1)"
echo "differing lines: $(diff --speed-large-files "$out/java" "$out/port" | grep -c '^[<>]')"
echo "java:"; sed -n "$((line > 4 ? line - 4 : 1)),${line}p" "$out/java" | cut -c1-"${WIDTH:-700}"
echo "port:"; sed -n "${line}p" "$out/port" | cut -c1-"${WIDTH:-700}"
exit 1
