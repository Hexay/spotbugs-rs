#!/usr/bin/env bash
# Builds the port with a linker map and lists the functions where it spends its time.
# Usage: tools/profile.sh <spotbugs args...>
# CALLERS=<text> asks who calls a function instead. COUNT=<n> sets the length of the lists.
set -eu
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd -W 2>/dev/null || pwd)"
out="$root/target/profiling"
CARGO_PROFILE_RELEASE_DEBUG=0 cargo rustc --release -j 2 --bin spotbugs --target-dir "$out" \
  --manifest-path "$root/Cargo.toml" -- -C "link-arg=/MAP:$out/spotbugs.map" 2>&1 | tail -1
py -3 "$root/tools/profile-top.py" -n "${COUNT:-45}" ${CALLERS:+-callers "$CALLERS"} \
  "$out/release/spotbugs.exe" "$out/spotbugs.map" "$@" | cut -c1-"${WIDTH:-170}"
