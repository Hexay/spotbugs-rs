#!/usr/bin/env bash
# Compares the port with the other programs in bin/, by the cases in tools/workflow-cases.txt.
# Usage: tools/parity-workflow.sh [regular expression for the cases]
# Needs $oracle_dir (default: oracle/ next to src/). JDK is the directory of another Java. KEEP=1 uses what the original wrote before.
set -u
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd -W 2>/dev/null || pwd)"
oracle_dir="${oracle_dir:-$root/oracle}"
. "$root/tools/one-jvm.sh"
. "$root/tools/mask.sh"
port="${PORT:-$root/target/release/spotbugs.exe}"
home="$oracle_dir/spotbugs-4.10.5"
work="$root/target/parity-workflow"
input="$work/in"
written="$work/out"
native_root="$root"
package=edu.umd.cs.findbugs
kept="$work/kept"
if [ -n "${JDK:-}" ]; then
  export JAVA_HOME="$JDK"
  kept="$work/kept-$(basename "$JDK")"
fi
mkdir -p "$input" "$work/bin" "$kept"

# Reports of two versions of a program, made once so that the kept results stay valid.
if [ ! -f "$input/ready" ]; then
  report() { "$port" -textui "$@" >/dev/null 2>&1; }
  tests="$oracle_dir/testcases/testcases.jar"
  report -low -xml:withMessages -release r1 -projectName one -output "$input/a.xml" "$home/lib/dom4j-2.2.0.jar"
  report -medium -xml -release r2 -output "$input/b.xml" "$home/lib/dom4j-2.2.0.jar"
  report -low -xml:withMessages -release new -sourcepath "$input" -output "$input/c.xml" "$home/lib/jaxen-2.0.6.jar" "$home/lib/commons-io-2.22.0.jar"
  report -low -xml:withMessages -output "$input/t.xml" "$tests"
  report -high -xml:withMessages -release high -output "$input/th.xml" "$tests"
  gzip -c "$input/b.xml" >"$input/b.xml.gz"
  : >"$input/empty.xml"
  touch "$input/ready"
fi
cp -r "$root"/tools/workflow-inputs/* "$input/"

# Prints the class that a script or an option of spotbugs.bat starts.
class_of() {
  local file
  if [ "$1" = spotbugs ]; then
    grep -A1 -- "\"%firstArg%\"==\"$2\"" "$home/bin/spotbugs.bat" | sed -n 's/^set fb_mainclass=\([A-Za-z.]*\).*/\1/p'
    return
  fi
  if [ "$1" = fb ]; then echo $package.workflow.FB; return; fi
  for file in "$home/bin/$1" "$home/bin/experimental/$1"; do
    [ -f "$file" ] && sed -n 's/.*fbwrap" \([A-Za-z0-9.]*\).*/\1/p' "$file" && return
  done
}

# Java leaves out its own time profile, with the line break, if reading a report took no time worth
# mentioning; whether it did differs from run to run.
mask_profile() { sed -b -E 's|^( *)<FindBugsProfile></FindBugsProfile>|\1<FindBugsProfile>\n\1</FindBugsProfile>|'; }

# A new summary has the time of the run, while its report can have the time of an older one.
mask_new_summary() {
  local time
  time="$(grep -a -m1 -oE '<FindBugsSummary timestamp="[^"]+"' "$1" | cut -d'"' -f2)"
  if [ -n "$time" ] && [ "$(date -d "$time" +%s)" -ge "$((started_ms / 1000))" ]; then
    sed -b -E '/<FindBugsSummary /s/ timestamp="[^"]*"/ timestamp="now"/' "$1"
  else
    cat "$1"
  fi
}

original() { "${JDK:+$JDK/bin/}java" -Xmx640m -cp "$home/lib/*" "$@"; }

# Runs a command in the input directory; its results go to a directory of their own.
capture() {
  local target=$1 stdin=$2
  shift 2
  rm -rf "$written" "$target"
  mkdir -p "$written" "$target"
  started_ms="$(date +%s%3N)"
  (cd "$input" && "$@" >"$target/stdout.raw" 2>"$target/stderr.raw" <"$stdin")
  echo $? >"$target/exit"
  local file name
  mask "$target/stdout.raw" >"$target/raw"
  mask_new_summary "$target/raw" >"$target/stdout"
  mask "$target/stderr.raw" >"$target/stderr"
  rm "$target/stdout.raw" "$target/stderr.raw" "$target/raw"
  (cd "$written" && find . -type f | sort) >"$target/files"
  while read -r file; do
    name="file-$(echo "$file" | tr '/' '_')"
    case "$file" in
      *.jar | *.zip | *.z0p.gz) cp "$written/$file" "$target/$name"; continue ;;
      *.gz) gunzip -c "$written/$file" >"$target/raw" ;;
      *) cp "$written/$file" "$target/raw" ;;
    esac
    mask "$target/raw" >"$target/masked"
    mask_new_summary "$target/masked" >"$target/$name"
    rm "$target/raw" "$target/masked"
  done <"$target/files"
}

compare() {
  local line=$1 stdin=/dev/null name key class file
  OUT="$written"
  ORACLE="$home"
  TESTS="$oracle_dir/testcases"
  eval "set -- $line"
  case "$1" in stdin=*) stdin="$input/${1#stdin=}"; shift ;; esac
  name=$1
  shift
  key="$(echo "$line" | md5sum | cut -c1-12)"
  local expected="$kept/$key" actual="$work/actual/$key" program="$work/bin/$name.exe"
  if [ -z "${KEEP:-}" ] || [ ! -f "$expected/files" ]; then
    class="$(class_of "$name" "${1:-}")"
    if [ "$name" = spotbugs ]; then
      capture "$expected" "$stdin" one_jvm original "$class" "${@:2}"
    else
      capture "$expected" "$stdin" one_jvm original "$class" "$@"
    fi
  fi
  ln -f "$port" "$program" 2>/dev/null || cp "$port" "$program"
  capture "$actual" "$stdin" "$program" "$@"
  for file in "$expected"/*; do
    if grep -aq '<FindBugsProfile></FindBugsProfile>' "$file"; then
      mask_profile <"$file" >"$work/masked" && mv "$work/masked" "$file"
    fi
  done
  if diff -rq "$expected" "$actual" >/dev/null; then
    passed=$((passed + 1))
    return
  fi
  echo "FAIL $line   [$key]"
  diff -ra "$expected" "$actual" | cut -c1-220 | head -"${LINES_SHOWN:-6}"
}

passed=0
total=0
while IFS= read -r line <&3; do
  case "$line" in '' | '#'*) continue ;; esac
  if [ $# -gt 0 ] && ! echo "$line" | grep -qE -- "$1"; then continue; fi
  total=$((total + 1))
  compare "$line"
done 3<"$root/tools/workflow-cases.txt"
echo "$passed of $total equal"
[ "$passed" = "$total" ]
