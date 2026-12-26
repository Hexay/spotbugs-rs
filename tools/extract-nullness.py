"""Turns the calls in DefaultNullnessAnnotations.java into resources/default_nullness.txt."""

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
JAVA = ROOT / "upstream/spotbugs/src/main/java/edu/umd/cs/findbugs"
CALL = re.compile(
    r"(?:database|db)\.add(Default|Field|Method|MethodParameter)Annotation\((.*?)\);", re.DOTALL
)


def constants(path):
    text = path.read_text(encoding="utf-8")
    pairs = re.findall(r"String (\w+)\s*=\s*\"([^\"]*)\"", text)
    return dict(pairs)


def main():
    known = constants(JAVA / "util/Values.java")
    text = (JAVA / "ba/DefaultNullnessAnnotations.java").read_text(encoding="utf-8")
    known.update(constants(JAVA / "ba/DefaultNullnessAnnotations.java"))
    text = re.sub(r"^\s*//.*$", "", text, flags=re.MULTILINE)
    lines = []
    for kind, arguments in CALL.findall(text):
        fields = [kind]
        for argument in re.split(r",\s*", arguments.strip()):
            name = argument.rsplit(".", 1)[-1]
            if argument.startswith('"'):
                fields.append(argument.strip('"'))
            elif name in known:
                fields.append(known[name])
            elif re.fullmatch(r"true|false|\d+|(AnnotationDatabase\.)?Target\.\w+|NullnessAnnotation\.\w+", argument):
                fields.append(name)
            else:
                sys.exit(f"cannot read {argument!r} in {arguments!r}")
        lines.append(" ".join(fields))
    expected = len(re.findall(r"(?:database|db)\.add\w*Annotation\(", text))
    if len(lines) != expected:
        sys.exit(f"found {len(lines)} of {expected} calls")
    target = ROOT / "resources/default_nullness.txt"
    target.write_text("\n".join(lines) + "\n", encoding="utf-8", newline="\n")
    print(f"{len(lines)} annotations")


main()
