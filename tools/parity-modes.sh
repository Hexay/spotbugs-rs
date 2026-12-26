#!/usr/bin/env bash
# Runs tools/parity-all.sh with other detectors, effort levels and limits than the usual ones.
# Prints failures and totals only. A mode whose run was stopped can be named to run it alone.
# Usage: tools/parity-modes.sh [regex for the names of the modes to run]
set -u
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
wanted="${1:-.}"
failed=0

mode() {
  local name="$1"
  shift
  [[ "$name" =~ $wanted ]] || return 0
  echo "== $name"
  # The lines with only a count and a bug type are left out.
  PARITY_OUT="$root/target/parity-$name" bash "$root/tools/parity-all.sh" "$@" 2>&1 |
    grep --line-buffered -vE '^ *[0-9]+ [A-Za-z0-9]+(_[A-Za-z0-9]+)*$|^PASS'
  [ "${PIPESTATUS[0]}" -eq 0 ] || failed=1
}

mode all-text -textui -low -visitors PORTED
mode all-xml -textui -low -visitors PORTED -xml:withMessages
mode max -textui -low -effort:max -experimental -xml:withMessages
mode min -textui -low -effort:min
mode less -textui -low -effort:less -xml:withMessages
mode relaxed-xml -textui -relaxed -xml:withMessages
mode relaxed-text -textui -relaxed
mode relaxed-all -textui -relaxed -visitors PORTED -xml:withMessages
exit $failed
