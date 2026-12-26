#!/usr/bin/env bash
# Separate copies of the port for work in parallel.
#   tools/lane.sh new <name>    copies the port to target/lanes/<name>
#   tools/lane.sh diff <name>   lists what the lane changed since then
#   tools/lane.sh merge <name>  merges that into the port; conflicts get markers and are listed
set -eu
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
lane="$root/target/lanes/$2"
base="$root/target/lanes/$2.base"
parts=(src tests tools resources Cargo.toml Cargo.lock)

changed() { (diff -rq "$base" "$lane" -x target || true) | grep -v ': target$' || true; }

case "$1" in
  new)
    [ ! -e "$lane" ] || { echo "$lane exists"; exit 1; }
    for copy in "$lane" "$base"; do
      mkdir -p "$copy"
      for part in "${parts[@]}"; do cp -r "$root/$part" "$copy/"; done
    done
    echo "$lane"
    ;;
  diff) changed ;;
  merge)
    (cd "$lane" && find "${parts[@]}" -type f) | while read -r file; do
      if [ -f "$base/$file" ] && cmp -s "$base/$file" "$lane/$file"; then continue; fi
      mkdir -p "$(dirname "$root/$file")"
      if [ ! -f "$root/$file" ]; then
        cp "$lane/$file" "$root/$file"
        echo "added    $file"
      elif [ ! -f "$base/$file" ]; then
        echo "BOTH ADDED $file"
      elif git merge-file "$root/$file" "$base/$file" "$lane/$file" 2>/dev/null; then
        echo "merged   $file"
      else
        echo "CONFLICT $file"
      fi
    done
    ;;
esac
