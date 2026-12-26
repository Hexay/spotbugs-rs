#!/usr/bin/env bash
# Lists the calls in methods of BCEL. Usage: tools/bcel/calls.sh <method regex> <class>...
# Needs JAVA_HOME.
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
source "$root/tools/python.sh"
regex="$1"
shift
"$JAVA_HOME/bin/javap" -l -c -p -cp "${ORACLE_DIR:-$root/oracle}/spotbugs-4.10.5/lib/bcel-6.13.0.jar" "$@" |
  tr -d '\r' | python3_ "$root/tools/bcel/calls.py" "$regex"
