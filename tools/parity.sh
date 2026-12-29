#!/usr/bin/env bash
# Runs Java SpotBugs and the Rust port with identical arguments and compares stdout, stderr, exit
# code and written files. Usage: tools/parity.sh <spotbugs args...>
#   tools/parity.sh -textui -visitors FindFloatMath -xml:withMessages foo.jar
#   tools/parity.sh -textui -visitors FindFloatMath -html=@OUT@/a.html foo.jar
# @OUT@ stands for an empty directory; what is in it afterwards is compared too, .gz unpacked.
# @ROOT@ stands for the directory of this copy of the port, so that copies share cache entries.
# The masked output of the original is cached in oracle/cache, by arguments and the content of
# those that are files or directories. ORACLE_ONLY=1 compares the oracle with itself. ORACLE_HEAP
# sets its heap limit. STDIN_FILE is the standard input.
# JDK is the directory of another Java than the usual one, for both sides.
# ORACLE_DIR lets several copies of the port share one oracle. PARITY_OUT is the output directory;
# runs at the same time need different ones.
# Exit code 0: identical. 3: only the order of dereferences differs, see tools/hash-order.py.
set -u
# LaunchAppropriateUI opens a window, which keeps the JVM lock, unless it is told not to.
case "${1:-}" in
  -textui | -help | -version) ;;
  *) echo "the first argument must be -textui, -help or -version"; exit 2 ;;
esac
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
oracle_dir="${ORACLE_DIR:-$root/oracle}"
jar="$oracle_dir/spotbugs-4.10.5/lib/spotbugs.jar"
out="${PARITY_OUT:-$root/target/parity}"
mkdir -p "$out" "$oracle_dir/cache"
source "$root/tools/one-jvm.sh"
source "$root/tools/mask.sh"
source "$root/tools/python.sh"
# Forward slashes and a drive letter, as Java and the port see it.
native_root="$(cygpath -m "$root" 2>/dev/null || echo "$root")"
written="$native_root/target/parity/written-$$"
trap 'rm -rf "$written"' EXIT
stdin="${STDIN_FILE:-/dev/null}"
[ -z "${JDK:-}" ] || export JAVA_HOME="$JDK"
# On Linux the original ignores -version and -help without a screen, which the executable does not.
[ "$1" = -textui ] || export DISPLAY="${DISPLAY:-:0}"

# The full compiler takes five times the CPU time in such short runs.
oracle() { one_jvm "${JDK:+$JDK/bin/}java" "-Xmx${ORACLE_HEAP:-1g}" -XX:TieredStopAtLevel=1 -XX:+UseSerialGC -jar "$jar" "$@" <"$stdin"; }
port() { "${PORT:-$root/target/release/spotbugs}" "$@" <"$stdin"; }

# run <directory> <command> <args...> leaves masked results in the directory.
run() {
  local dir="$1" command="$2" stream file
  shift 2
  rm -rf "$dir" "$written"
  mkdir -p "$dir/files" "$written"
  started_ms="$(date +%s)000"
  local args=("${@//@OUT@/$written}")
  "$command" "${args[@]//@ROOT@/$native_root}" >"$dir/raw.stdout" 2>"$dir/raw.stderr"
  echo $? >"$dir/exit"
  for stream in stdout stderr; do
    mask "$dir/raw.$stream" >"$dir/$stream"
    rm "$dir/raw.$stream"
  done
  for file in "$written"/*; do
    [ -f "$file" ] || continue
    case "$file" in
      *.gz) gunzip -c "$file" >"$dir/raw" ;;
      *) cp "$file" "$dir/raw" ;;
    esac
    mask "$dir/raw" >"$dir/files/$(basename "$file")"
    rm "$dir/raw"
  done
}

content_hash() {
  if [ -f "$1" ]; then
    sha1sum <"$1"
  elif [ -d "$1" ]; then
    (cd "$1" && find . -type f | LC_ALL=C sort | tr '\n' '\0' | xargs -0 sha1sum) | sha1sum
  fi
}

# The tag keeps apart older entries, whose carriage returns were lost.
key="$({
  printf '%s\n' "line ends kept" "$@"
  for arg in "$@"; do content_hash "${arg//@ROOT@/$root}"; done
  [ -z "${STDIN_FILE:-}" ] || content_hash "$STDIN_FILE"
  [ -z "${JDK:-}" ] || cat "$JDK/release"
} | sha1sum | cut -c1-40)"
expected="$oracle_dir/cache/$key"
if [ ! -d "$expected" ]; then
  partial="$expected.partial.$$"
  run "$partial" oracle "$@"
  if grep -qx 12[67] "$partial/exit"; then
    cat "$partial/stderr"
    rm -r "$partial"
    echo "JAVA DID NOT START"
    exit 2
  fi
  # Running out of memory says something about the limit, not about SpotBugs.
  if grep -q OutOfMemoryError "$partial/stderr" "$partial/stdout"; then
    echo "ORACLE OUT OF MEMORY (set ORACLE_HEAP)"
    exit 2
  fi
  # Windows refuses to rename a directory while a virus scanner reads it.
  [ -d "$expected" ] || mv "$partial" "$expected" 2>/dev/null || expected="$partial"
fi
[ -z "${EXPECTED_ONLY:-}" ] || { echo "$expected"; exit 0; }
if [ -n "${ORACLE_ONLY:-}" ]; then run "$out/actual" oracle "$@"; else run "$out/actual" port "$@"; fi

status=0
compare() {
  if cmp -s "$expected/$1" "$out/actual/$1"; then
    echo "MATCH $1"
  elif [ "$1" = stdout ] && python3_ "$root/tools/hash-order.py" "$expected/stdout" "$out/actual/stdout"; then
    echo "ORDER stdout"
    [ "$status" -ne 0 ] || status=3
  else
    echo "DIFF  $1"
    diff -a "$expected/$1" "$out/actual/$1" 2>&1 | cut -c1-240 | head -"${LINES_SHOWN:-20}"
    status=1
  fi
}
for stream in exit stdout stderr; do compare "$stream"; done
# Entries cached before files were compared have no such directory.
for file in $( (ls "$expected/files" "$out/actual/files" 2>/dev/null) | grep -v ':$' | sort -u); do
  compare "files/$file"
done
exit $status
