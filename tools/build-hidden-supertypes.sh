#!/usr/bin/env bash
# Compiles tests/cli/files/hidden-supertypes/Hidden.java and removes the classes that are to be
# missing. Needs a JDK in JAVA_HOME.
set -eu
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
dir="$root/tests/cli/files/hidden-supertypes"
rm -f "$dir"/*.class
"$JAVA_HOME/bin/javac" --release 8 -Xlint:-options -g -d "$(cygpath -m "$dir" 2>/dev/null || echo "$dir")" \
  "$(cygpath -m "$dir/Hidden.java" 2>/dev/null || echo "$dir/Hidden.java")"
rm "$dir/Absent.class" "$dir/AbsentClass.class"
