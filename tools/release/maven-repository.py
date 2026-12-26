"""Adds the drop-in jar to a Maven repository, under the coordinates of the original.

Usage: python3 tools/release/maven-repository.py <repository> <version> <jar> <POM of the original>
Only a version of the same artifact can replace the original in the SpotBugs plugin of Maven.
"""
import hashlib
import re
import shutil
import sys
from pathlib import Path

GROUP, ARTIFACT, ORIGINAL = "com.github.spotbugs", "spotbugs", "4.10.5"


def pom(original, version):
    text = Path(original).read_text(encoding="utf-8")
    # Otherwise Gradle looks for a file with its own metadata.
    text = re.sub(r"  <!--.*?-->\n", "", text, flags=re.S)
    # They are not to blame for this version.
    text = re.sub(r"  <(developers|scm)>.*?</\1>\n", "", text, flags=re.S)
    for old, new in {
        f"<version>{ORIGINAL}</version>\n  <name>SpotBugs</name>":
            f"<version>{version}</version>\n  <name>SpotBugs with spotbugs-rs (unofficial)</name>",
        "<description>SpotBugs: Because it is easy!</description>":
            f"<description>SpotBugs {ORIGINAL}, run by its unofficial Rust port</description>",
        "<url>https://spotbugs.github.io/</url>": "<url>https://github.com/Hexay/spotbugs-rs</url>",
    }.items():
        assert text.count(old) == 1, old
        text = text.replace(old, new)
    return text


def metadata(versions):
    listed = "\n".join(f"      <version>{version}</version>" for version in versions)
    return (
        '<?xml version="1.0" encoding="UTF-8"?>\n<metadata>\n'
        f"  <groupId>{GROUP}</groupId>\n  <artifactId>{ARTIFACT}</artifactId>\n  <versioning>\n"
        f"    <release>{versions[-1]}</release>\n    <versions>\n{listed}\n    </versions>\n"
        "  </versioning>\n</metadata>\n")


def main(repository, version, jar, original):
    artifact = Path(repository, *GROUP.split("."), ARTIFACT)
    directory = artifact / version
    directory.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(jar, directory / f"{ARTIFACT}-{version}.jar")
    (directory / f"{ARTIFACT}-{version}.pom").write_text(pom(original, version), encoding="utf-8")
    number = lambda name: [int(part) for part in re.findall(r"\d+", name)]
    versions = sorted((path.name for path in artifact.iterdir() if path.is_dir()), key=number)
    (artifact / "maven-metadata.xml").write_text(metadata(versions), encoding="utf-8")
    for path in [*directory.glob("*.jar"), *directory.glob("*.pom"), artifact / "maven-metadata.xml"]:
        for kind in ("sha1", "sha256"):
            digest = hashlib.new(kind, path.read_bytes()).hexdigest()
            Path(f"{path}.{kind}").write_text(digest)


main(*sys.argv[1:])
