#!/usr/bin/env bash
# Compares target/jar/spotbugs.jar, which starts the port, with the original jar, and checks which
# of both did the work. Usage: tools/parity-jar.sh [regex for the names of the cases]
# Needs JAVA_HOME; run tools/build-jar.sh first.
set -u
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
root="$(cygpath -m "$root" 2>/dev/null || echo "$root")"
oracle_dir="$root/oracle"
. "$root/tools/one-jvm.sh"
. "$root/tools/mask.sh"
lib="$oracle_dir/spotbugs-4.10.5/lib"
files="$root/tests/cli/files"
out="$root/target/parity-jar"
# For mask.sh.
native_root="$root" written="$out/written"
rm -rf "$out"
for home in original patched; do
  mkdir -p "$out/$home/home/plugin"
  cp -r "$lib" "$out/$home/home/lib"
done
cp "$root/target/jar/spotbugs.jar" "$out/patched/home/lib/spotbugs.jar"
failed=0

# run <original|patched> <arguments of java...>; HOME_DIR stands for the installation.
run() {
  local kind="$1" dir="$out/$1"
  shift
  started_ms="$(date +%s)000"
  one_jvm "$JAVA_HOME/bin/java" -Xmx640m "${@//HOME_DIR/$dir/home}" \
    >"$dir/raw.stdout" 2>"$dir/raw.stderr" <"$stdin"
  echo $? >"$dir/exit"
  for stream in stdout stderr; do
    mask "$dir/raw.$stream" | sed -b "s|$kind/home|HOME|g" >"$dir/$stream"
  done
}

# compare <port|Java> <name> <arguments of java...>
compare() {
  local worker="$1" name="$2" same=1 stream
  shift 2
  [[ "$name" =~ $only ]] || return 0
  # Anything else could open the window of the original, which waits for somebody to close it.
  if [ $# -lt 3 ] && [[ "$1" != -Djava.awt.headless=true ]]; then echo "too few arguments: $name"; exit 2; fi
  run original "$@"
  run patched "$@"
  for stream in exit stdout stderr; do
    cmp -s "$out/original/$stream" "$out/patched/$stream" || same=0
  done
  local differences
  differences="$(for stream in exit stdout stderr; do
    diff -a "$out/original/$stream" "$out/patched/$stream" | cut -c1-200 | head -6
  done)"
  run patched -Dspotbugs.rs.verbose=true "$@"
  if ! grep -aqE "^spotbugs-rs: run by (the )?$worker" "$out/patched/stderr"; then
    same=0
    differences="$differences
not run by $worker: $(grep -a '^spotbugs-rs' "$out/patched/stderr")"
  fi
  if [ $same = 1 ]; then echo "PASS $name ($worker)"; return; fi
  failed=1
  echo "FAIL $name"
  echo "$differences"
}

only="${1:-.}"
stdin=/dev/null
jar=(-jar HOME_DIR/lib/spotbugs.jar)
direct=(-cp "HOME_DIR/lib/*" edu.umd.cs.findbugs.FindBugs2)
slf4j="$lib/slf4j-api-2.0.20.jar"
compare port jar-text "${jar[@]}" -textui -low "$slf4j"
compare port jar-without-interface "${jar[@]}" -low "$slf4j"
compare port jar-version "${jar[@]}" -version
compare port jar-version-without-screen -Djava.awt.headless=true "${jar[@]}" -version
compare port configuration "${jar[@]}" -textui -printConfiguration
compare port no-files "${jar[@]}" -textui
compare port unknown-option "${direct[@]}" -unknown "$slf4j"
compare port direct-xml "${direct[@]}" -low -xml:withMessages -exitcode "$slf4j"
compare port work-hard "${direct[@]}" -workHard -low -xml "$slf4j"
compare port errors "${direct[@]}" -low -effort:max -experimental "$files/hidden-supertypes/Leaking.class"
compare port empty-argument "${direct[@]}" -low -projectName "" -xml "$slf4j"
compare port quoted-argument "${direct[@]}" -low -projectName 'a "b" c\' -xml "$slf4j"
compare port execution-id -Dfindbugs.execution.id=1 "-Dspotbugs.home=HOME_DIR" "${direct[@]}" -low "$slf4j"
stdin="$files/list.txt"
compare port aux-from-input "${direct[@]}" -low -auxclasspathFromInput -xml "$slf4j"
stdin=/dev/null
compare Java property -Dfindbugs.openworld=true "${direct[@]}" -low "$slf4j"
compare Java french -Duser.language=fr "${direct[@]}" -low "$slf4j"
compare Java time-zone -Duser.timezone=Asia/Tokyo "${direct[@]}" -low -xml "$slf4j"
compare Java switched-off -Dspotbugs.rs=false "${direct[@]}" -low "$slf4j"
# Without a screen the original does not open its window.
compare Java window -Djava.awt.headless=true "${jar[@]}" -gui -low "$slf4j"
compare port window-by-default -Djava.awt.headless=true "${jar[@]}"
compare Java plugin-list "${direct[@]}" -low -pluginList "$lib/gson-2.14.0.jar" "$slf4j"
compare port stylesheet "${direct[@]}" -low -html:color.xsl "$slf4j"
compare Java own-stylesheet "${direct[@]}" -low "-html:$root/resources/plain.xsl" "$slf4j"
stdin="$files/list.txt"
compare Java input-for-both "${direct[@]}" -low -auxclasspathFromInput "-html:$root/resources/plain.xsl" "$slf4j"
stdin=/dev/null
for home in original patched; do cp "$lib/gson-2.14.0.jar" "$out/$home/home/plugin"; done
compare Java plugin-folder "${jar[@]}" -textui -low "$slf4j"
exit $failed
