"""Writes the Homebrew formula and the Scoop manifest of a release.

Usage: python3 tools/release/packages.py <version without v> <SHA256SUMS>
"""
import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent.parent
DESCRIPTION = "Unofficial Rust port of SpotBugs, which finds bugs in Java programs"
HOMEPAGE = "https://github.com/Hexay/spotbugs-rs"

FORMULA = """\
# Written by tools/release/packages.py.
class SpotbugsRs < Formula
  desc "{description}"
  homepage "{homepage}"
  version "{version}"
  license "LGPL-2.1-or-later"

  depends_on "openjdk@17"
  conflicts_with "spotbugs", because: "both install `spotbugs`"

  on_macos do
    on_arm do
{mac_arm}
    end
    on_intel do
{mac_intel}
    end
  end
  on_linux do
    on_arm do
{linux_arm}
    end
    on_intel do
{linux_intel}
    end
  end

  def install
    libexec.install "spotbugs"
    (bin/"spotbugs").write_env_script libexec/"spotbugs", Language::Java.overridable_java_home_env("17")
  end

  test do
    assert_match "4.10.5", shell_output("#{{bin}}/spotbugs -version")
  end
end
"""


def main(version, sums):
    lines = Path(sums).read_text().replace("*", "").splitlines()
    digests = {name: digest for digest, name in (line.split() for line in lines)}

    def url(archive):
        return f"{HOMEPAGE}/releases/download/v{version}/{archive}"

    def source(target):
        archive = f"spotbugs-rs-{target}.tar.gz"
        return f'      url "{url(archive)}"\n      sha256 "{digests[archive]}"'

    formula = FORMULA.format(
        description=DESCRIPTION, homepage=HOMEPAGE, version=version,
        mac_arm=source("aarch64-apple-darwin"), mac_intel=source("x86_64-apple-darwin"),
        linux_arm=source("aarch64-unknown-linux-musl"), linux_intel=source("x86_64-unknown-linux-musl"))
    name = "spotbugs-rs-x86_64-pc-windows-msvc"
    manifest = {
        "version": version,
        "description": DESCRIPTION,
        "homepage": HOMEPAGE,
        "license": "LGPL-2.1-or-later",
        "suggest": {"JDK": ["java/temurin17-jdk", "java/openjdk17"]},
        "architecture": {"64bit": {"url": url(f"{name}.zip"), "hash": digests[f"{name}.zip"]}},
        "extract_dir": name,
        "bin": "spotbugs.exe",
    }
    for path, text in {
        "Formula/spotbugs-rs.rb": formula,
        "bucket/spotbugs-rs.json": json.dumps(manifest, indent=4) + "\n",
    }.items():
        (ROOT / path).parent.mkdir(exist_ok=True)
        (ROOT / path).write_text(text, newline="\n")


main(*sys.argv[1:])
