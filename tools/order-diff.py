"""Shows what tools/hash-order.py still finds different in two reports.

Usage: py -3 tools/order-diff.py <expected> <actual> [lines]
"""
import difflib
import importlib.util
import itertools
import pathlib
import sys

arguments = sys.argv[1:]
source = pathlib.Path(__file__).with_name("hash-order.py").read_text(encoding="utf-8")
names = {}
# The last statement compares and exits.
exec(source[: source.rindex("sys.exit(")], names)
expected, actual = (names["normal"](path).splitlines() for path in arguments[:2])
limit = int(arguments[2]) if len(arguments) > 2 else 40
for line in itertools.islice(difflib.unified_diff(expected, actual, lineterm="", n=2), limit):
    print(line[:230])
