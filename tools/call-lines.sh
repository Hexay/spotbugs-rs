#!/usr/bin/env bash
# Lists the lines where a method of the JDK calls another one, for src/classpath/stack_lines.rs.
# Usage: tools/call-lines.sh <jdk> <module> <class> <method> <called method>
set -u
"$1/bin/javap" -p -c -l --module "$2" "$3" | tr -d '\r' | awk -v method="$4" -v called="$5" '
  function finish(   i, j, line) {
    for (i = 1; i <= calls; i++) {
      line = 0
      for (j = 1; j <= lines; j++) if (start[j] <= pc[i]) line = number[j]
      print line, text[i]
    }
    calls = lines = 0
  }
  /^  [^ ].*\(.*\).*;$/ { finish(); inside = index($0, " " method "(") > 0; if (inside) print "-- " $0 }
  !inside { next }
  /^ +[0-9]+: invoke/ && index($0, called) { pc[++calls] = $1 + 0; sub(/.*\/\/ /, ""); text[calls] = $0 }
  /^ +line [0-9]+: [0-9]+/ { number[++lines] = $2 + 0; start[lines] = $3 }
  END { finish() }
'
