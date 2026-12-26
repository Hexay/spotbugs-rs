"""Turns the calls in CheckReturnAnnotationDatabase.java into resources/check_return.txt."""

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
JAVA = Path("upstream/spotbugs/src/main/java/edu/umd/cs/findbugs/ba/CheckReturnAnnotationDatabase.java")
CALL = re.compile(
    r"(addMethodAnnotation|addDefaultMethodAnnotation|addWarningAboutSubmit)\((.*?)\);\s*(?=add|\n|\}|//|Analysis)",
    re.DOTALL,
)
ARGUMENT = re.compile(r'\s*("[^"]*"|[^,]+)\s*(?:,|$)')


def between(text, start, end):
    first = text.index(start)
    return text[first : text.index(end, first)]


def read(value, known):
    if value.startswith('"'):
        return value.strip('"')
    if value.endswith(".class"):
        return value[: -len(".class")]
    return known.get(value, value)


def lines_of(source, submit, known):
    for kind, arguments in CALL.findall(source):
        fields = [read(field.strip(), known) for field in ARGUMENT.findall(arguments)]
        if kind == "addWarningAboutSubmit":
            named = {**known, "c.getName()": "java.util.concurrent." + fields[0]}
            yield from lines_of(submit, "", named)
            continue
        level = fields.pop().rsplit("CHECK_RETURN_VALUE_", 1)[1]
        fields[0] = fields[0].replace(".", "/")
        if len(fields) != (1 if kind == "addDefaultMethodAnnotation" else 4):
            sys.exit(f"cannot read {arguments!r}")
        yield " ".join([level, *fields])


def main():
    path = next(p / JAVA for p in ROOT.parents if (p / JAVA).exists()) if len(sys.argv) < 2 else Path(sys.argv[1])
    text = path.read_text(encoding="utf-8")
    known = dict(re.findall(r'String (\w+) = "([^"]*)";', text))
    known["Const.CONSTRUCTOR_NAME"] = "<init>"
    submit = between(text, "private void addWarningAboutSubmit(", "getResolvedAnnotationOnConstructor")
    submit = submit.split("{", 1)[1]
    body = between(
        text, "setMissingClassWarningsSuppressed(true);", "setMissingClassWarningsSuppressed(missingClass"
    )
    lines = list(lines_of(body, submit, known))
    calls = len(re.findall(r"add(?:Default)?MethodAnnotation\(", body))
    expected = calls + 3 * body.count("addWarningAboutSubmit(")
    if len(lines) != expected:
        sys.exit(f"found {len(lines)} of {expected} calls")
    target = ROOT / "resources/check_return.txt"
    target.write_text("\n".join(lines) + "\n", encoding="utf-8", newline="\n")
    print(f"{len(lines)} annotations")


main()
