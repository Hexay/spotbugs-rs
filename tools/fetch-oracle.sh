#!/usr/bin/env bash
# Downloads what the comparisons need: the original into oracle/, its source into upstream/, and
# compiles its test cases. Leaves out what is there. Usage: tools/fetch-oracle.sh [--no-testcases]
# Needs git, and JAVA_HOME (JDK 11) for the test cases.
set -eu
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
version=4.10.5
digest=cce3244900cc215ccd9f5a8db29ed9468fc47824faf662f4fad005343d96007e
archive="$root/oracle/spotbugs-$version.tgz"
mkdir -p "$root/oracle/cache"
if [ ! -d "$root/oracle/spotbugs-$version" ]; then
  curl -fsSL --retry 3 -o "$archive" \
    "https://github.com/spotbugs/spotbugs/releases/download/$version/spotbugs-$version.tgz"
  echo "$digest  $archive" | sha256sum -c - >/dev/null
  tar -xzf - -C "$root/oracle" <"$archive"
fi
[ "${1:-}" != --no-testcases ] || exit 0
[ -d "$root/upstream" ] ||
  git -c advice.detachedHead=false clone -q --depth 1 --branch "$version" https://github.com/spotbugs/spotbugs "$root/upstream"
[ -f "$root/oracle/testcases/testcases.jar" ] || bash "$root/tools/build-testcases.sh"
