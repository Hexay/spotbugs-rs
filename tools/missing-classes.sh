#!/usr/bin/env bash
# Shows which code of the Java original first reports each missing class, as a chain of callers.
# Usage: tools/missing-classes.sh <regex for class names> <spotbugs args...>
#   tools/missing-classes.sh 'gradle.*Ref' -textui -low foo.jar
set -u
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
oracle_dir="${ORACLE_DIR:-$root/oracle}"
source "$root/tools/one-jvm.sh"
wanted="$1"
shift
config="$root/tools/missing-classes.xml"
# log4j takes a drive letter for the scheme of a URI.
config="file:///$(cygpath -m "$config" 2>/dev/null || echo "${config#/}")"
one_jvm java "-Xmx${ORACLE_HEAP:-1g}" "-Dlog4j2.configurationFile=$config" \
  -jar "$oracle_dir/spotbugs-4.10.5/lib/spotbugs.jar" "$@" 2>&1 >/dev/null </dev/null |
  tr -d '\r' | WANTED="$wanted" awk '
    function finish() {
      if (chain != "" && name ~ ENVIRON["WANTED"] && !(name in seen)) { seen[name]; print name "\n" chain }
      chain = ""; frames = 0
    }
    /^@@ / { finish(); name = $0; next }
    /^java\.lang\.ClassNotFoundException/ && /: / { name = name " " $0; next }
    /^\tat / && frames < 16 && !/AbstractBugReporter|DelegatingBugReporter|reportMissingClass/ {
      sub(/^\tat edu\.umd\.cs\.findbugs\./, "  "); sub(/^\tat /, "  "); chain = chain $0 "\n"; frames++
    }
    END { finish() }'
