#!/usr/bin/env bash
# Compares the control flow graphs and the facts of a dataflow analysis with those of Java SpotBugs.
# Usage: tools/dataflow-parity.sh <Dataflow class> <jar> [option...], for example
#   tools/dataflow-parity.sh edu.umd.cs.findbugs.ba.LiveLocalStoreDataflow a.jar -effort:min
# The original's output is kept in target/dataflow; delete it there to run the original again.
set -u
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
oracle_dir="${ORACLE_DIR:-$root/oracle}"
source "$root/tools/one-jvm.sh"
analysis="$1"
jar="$2"
shift 2
# Without a reporting detector the original does not find out what fields contain.
visitors="TestDataflowAnalysis"
[ -n "${WITHOUT_FIELDS:-}" ] || visitors+=",FindFloatMath"
args=(-textui "$@" -visitors "$visitors" -xml "$jar")
key="${analysis##*.}-$(basename "$jar" .jar)${WITHOUT_FIELDS:+-no-fields}$*${ORACLE_PROPERTIES:-}"
key="$(echo "$key" | tr -c 'A-Za-z0-9.\n-' '_')"
out="$root/target/dataflow/$key"
mkdir -p "$out"

# The original gives new numbers to the constants of the instructions that it replaces.
clean() {
  LC_ALL=C sed -E -e 's/\r$//' -e '/^<\?xml/,$d' \
    -e 's/((get|put)(field|static)\[[0-9]+\]|invoke[a-z]+\[[0-9]+\])(\([0-9]\)) [0-9]+/\1\4 #/g'
}

# A copy, so that the port can be rebuilt in the meantime.
cp "$root/target/release/spotbugs.exe" "$out/spotbugs.exe" || exit 2

if [ ! -s "$out/java" ]; then
  one_jvm java "-Xmx${ORACLE_HEAP:-1g}" -Dfile.encoding=UTF-8 "-Ddataflow.classname=$analysis" \
    -Ddataflow.printcfg=true ${ORACLE_PROPERTIES:-} \
    -jar "$oracle_dir/spotbugs-4.10.5/lib/spotbugs.jar" "${args[@]}" 2>"$out/java.stderr" |
    clean >"$out/java.part"
  status="${PIPESTATUS[0]}"
  # Not kept if the original was cut off, as that would pass for its result later.
  [ "$status" -eq 0 ] || { echo "JAVA FAILED with $status"; tail -3 "$out/java.stderr"; exit 2; }
  mv "$out/java.part" "$out/java"
fi
SPOTBUGS_DATAFLOW="$analysis" "$out/spotbugs.exe" "${args[@]}" 2>"$out/port.stderr" |
  clean >"$out/port"

wc -l "$out/java" "$out/port" | head -2
grep -v 'classes needed\|^  ' "$out/port.stderr" | head -3
if [ -s "$out/java" ] && cmp -s "$out/java" "$out/port"; then
  echo "FACTS MATCH in $(grep -c '^Dataflow finished' "$out/java") methods"
  exit 0
fi
line="$(cmp "$out/java" "$out/port" | sed -E 's/.*line ([0-9]+).*/\1/')"
echo "FIRST DIFFERENCE at line $line, in $(head -"$line" "$out/java" | grep '^Method: ' | tail -1)"
echo "differing lines: $(diff --speed-large-files "$out/java" "$out/port" | grep -c '^[<>]')"
echo "java:"; sed -n "$((line > 6 ? line - 6 : 1)),${line}p" "$out/java" | cut -c1-"${WIDTH:-300}"
echo "port:"; sed -n "${line}p" "$out/port" | cut -c1-"${WIDTH:-300}"
exit 1
