#!/usr/bin/env bash
# Installs spotbugs-rs for Linux, macOS or Git Bash.
#   curl -fsSL https://raw.githubusercontent.com/Hexay/spotbugs-rs/master/install.sh | bash
# VERSION=v0.1.0 selects a release, INSTALL_DIR=<dir> a directory other than ~/.local/bin.
set -euo pipefail
releases=https://github.com/Hexay/spotbugs-rs/releases
directory="${INSTALL_DIR:-$HOME/.local/bin}"
case "$(uname -s)-$(uname -m)" in
  Linux-x86_64) target=x86_64-unknown-linux-musl ;;
  Linux-aarch64 | Linux-arm64) target=aarch64-unknown-linux-musl ;;
  Darwin-x86_64) target=x86_64-apple-darwin ;;
  Darwin-arm64) target=aarch64-apple-darwin ;;
  MINGW*-x86_64 | MSYS*-x86_64) target=x86_64-pc-windows-msvc ;;
  *) echo "There is no build for $(uname -s) $(uname -m); use cargo install instead." >&2; exit 1 ;;
esac
program=spotbugs archive="spotbugs-rs-$target.tar.gz"
case "$target" in *windows*) program=spotbugs.exe archive="spotbugs-rs-$target.zip" ;; esac
from="$releases/latest/download"
[ -z "${VERSION:-}" ] || from="$releases/download/$VERSION"

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
for file in "$archive" SHA256SUMS; do
  curl -fsSL --retry 3 -o "$work/$file" "$from/$file"
done
expected="$(tr -d '*' <"$work/SHA256SUMS" | awk -v name="$archive" '$2 == name { print $1 }')"
if command -v sha256sum >/dev/null; then
  actual="$(sha256sum <"$work/$archive" | cut -d' ' -f1)"
else
  actual="$(shasum -a 256 <"$work/$archive" | cut -d' ' -f1)"
fi
if [ -z "$expected" ] || [ "$expected" != "$actual" ]; then
  echo "The checksum of $archive is wrong." >&2
  exit 1
fi
case "$archive" in
  # Git Bash often lacks unzip, and its own tar cannot read zip files.
  *.zip) "$(cygpath -u "$SYSTEMROOT")/System32/tar.exe" -xf "$(cygpath -m "$work/$archive")" -C "$(cygpath -m "$work")" ;;
  *) tar -xzf "$work/$archive" -C "$work" ;;
esac
mkdir -p "$directory"
install -m 755 "$work/spotbugs-rs-$target/$program" "$directory/$program"
echo "Installed $directory/$program"
case ":$PATH:" in *":$directory:"*) ;; *) echo "Add $directory to PATH to call it as spotbugs." ;; esac
[ -n "${JAVA_HOME:-}" ] || command -v java >/dev/null ||
  echo "Install a JDK too: the analysis reads its classes."
