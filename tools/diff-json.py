"""Shows where two JSON files, such as SARIF reports on one line, differ.

Usage: py -3 tools/diff-json.py <expected> <actual> [number of differences to show]
"""
import json
import sys


def differences(expected, actual, path=""):
    if type(expected) is not type(actual):
        yield path, expected, actual
    elif isinstance(expected, dict):
        if list(expected) != list(actual):
            yield f"{path} (names)", list(expected), list(actual)
        for name in expected.keys() & actual.keys():
            yield from differences(expected[name], actual[name], f"{path}/{name}")
    elif isinstance(expected, list):
        if len(expected) != len(actual):
            yield f"{path} (length)", len(expected), len(actual)
        for index, pair in enumerate(zip(expected, actual)):
            yield from differences(*pair, f"{path}/{index}")
    elif expected != actual:
        yield path, expected, actual


expected, actual = (json.load(open(name, encoding="utf-8")) for name in sys.argv[1:3])
found = list(differences(expected, actual))
print(f"{len(found)} differences")
for path, old, new in found[: int(sys.argv[3]) if len(sys.argv) > 3 else 10]:
    print(path, f"  < {str(old)[:200]}", f"  > {str(new)[:200]}", sep="\n")
