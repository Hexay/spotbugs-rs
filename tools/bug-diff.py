"""Compares two XML reports bug by bug. Usage: py -3 tools/bug-diff.py <expected> <actual> [type]

Prints how many bugs of each type are missing or extra, or for one type which ones.
"""
import re
import sys
from collections import Counter


def bugs(path):
    text = open(path, encoding="utf-8", errors="replace").read()
    for block in re.findall(r"<BugInstance .*?</BugInstance>", text, re.S):
        attributes = dict(re.findall(r'(\w+)="([^"]*)"', block.split(">", 1)[0]))
        name = re.search(r"<Class .*?classname=\"([^\"]*)\"", block)
        method = re.search(r"<Method .*?name=\"([^\"]*)\" signature=\"([^\"]*)\"", block)
        lines = re.findall(r"<SourceLine [^>]*?role=\"([^\"]*)\"", block)
        variables = re.findall(r"<LocalVariable name=\"([^\"]*)\"[^>]*pc=\"([^\"]*)\"", block)
        place = (name and name[1], method and method.groups())
        yield attributes["type"], (place, attributes["priority"], tuple(variables), tuple(lines)), block


def main():
    expected, actual = (list(bugs(path)) for path in sys.argv[1:3])
    kind = sys.argv[3] if len(sys.argv) > 3 else None
    counts = [Counter(block for _, _, block in side) for side in (expected, actual)]
    for title, side, (own, other) in (
        ("missing", expected, counts),
        ("extra", actual, counts[::-1]),
    ):
        left = own - other
        found = [bug for bug in side if left[bug[2]] > 0]
        if kind is None:
            for name, count in sorted(Counter(bug[0] for bug in found).items()):
                print(title, count, name)
        else:
            for name, summary, _ in found:
                if name == kind:
                    print(title, *summary)


main()
