"""Adds the drop-in jar to a Maven repository, under the coordinates of the original.

Usage: python3 tools/release/maven-repository.py <repository> <version> <jar>
Only a version of the same artifact can replace the original in the SpotBugs plugin of Maven.
The SpotBugs plugin of Gradle asks for the annotations in the same version as SpotBugs, so the
original ones are there too, unchanged.
"""
import hashlib
import re
import shutil
import sys
import urllib.request
from pathlib import Path

GROUP, ORIGINAL = "com.github.spotbugs", "4.10.5"
PORT, ANNOTATIONS = "spotbugs", "spotbugs-annotations"
CENTRAL = "https://repo1.maven.org/maven2"


def original(artifact, extension):
    path = f"{GROUP.replace('.', '/')}/{artifact}/{ORIGINAL}/{artifact}-{ORIGINAL}.{extension}"
    with urllib.request.urlopen(f"{CENTRAL}/{path}", timeout=60) as response:
        return response.read()


def replaced(text, changes):
    for old, new in changes.items():
        assert text.count(old) == 1, old
        text = text.replace(old, new)
    return text


def pom(artifact, version):
    text = original(artifact, "pom").decode("utf-8")
    # Otherwise Gradle looks for a file with its own metadata.
    text = re.sub(r"  <!--.*?-->\n", "", text, flags=re.S)
    text = replaced(text, {f"<version>{ORIGINAL}</version>\n  <name>": f"<version>{version}</version>\n  <name>"})
    if artifact == ANNOTATIONS:
        return text
    # They are not to blame for this version.
    text = re.sub(r"  <(developers|scm)>.*?</\1>\n", "", text, flags=re.S)
    return replaced(text, {
        "<name>SpotBugs</name>": "<name>SpotBugs with spotbugs-rs (unofficial)</name>",
        "<description>SpotBugs: Because it is easy!</description>":
            f"<description>SpotBugs {ORIGINAL}, run by its unofficial Rust port</description>",
        "<url>https://spotbugs.github.io/</url>": "<url>https://github.com/Hexay/spotbugs-rs</url>",
    })


def metadata(artifact, versions):
    listed = "\n".join(f"      <version>{version}</version>" for version in versions)
    return (
        '<?xml version="1.0" encoding="UTF-8"?>\n<metadata>\n'
        f"  <groupId>{GROUP}</groupId>\n  <artifactId>{artifact}</artifactId>\n  <versioning>\n"
        f"    <release>{versions[-1]}</release>\n    <versions>\n{listed}\n    </versions>\n"
        "  </versioning>\n</metadata>\n")


def add(repository, artifact, version, write_jar):
    home = Path(repository, *GROUP.split("."), artifact)
    directory = home / version
    directory.mkdir(parents=True, exist_ok=True)
    jar, description, listing = (
        directory / f"{artifact}-{version}.jar", directory / f"{artifact}-{version}.pom", home / "maven-metadata.xml")
    write_jar(jar)
    description.write_bytes(pom(artifact, version).encode("utf-8"))
    number = lambda name: [int(part) for part in re.findall(r"\d+", name)]
    versions = sorted((path.name for path in home.iterdir() if path.is_dir()), key=number)
    listing.write_bytes(metadata(artifact, versions).encode("utf-8"))
    for path in (jar, description, listing):
        for kind in ("sha1", "sha256"):
            digest = hashlib.new(kind, path.read_bytes()).hexdigest()
            Path(f"{path}.{kind}").write_text(digest)


def main(repository, version, jar):
    add(repository, PORT, version, lambda path: shutil.copyfile(jar, path))
    add(repository, ANNOTATIONS, version, lambda path: path.write_bytes(original(ANNOTATIONS, "jar")))


main(*sys.argv[1:])
