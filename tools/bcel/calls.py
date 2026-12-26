"""Prints the line of each call and athrow per method: calls.py <method regex> < javap output"""
import re
import sys

wanted = re.compile(sys.argv[1])
method, code, lines = None, [], []


def flush():
    if not method or not wanted.search(method):
        return
    print(method)
    for pc, text in code:
        line = max((l for l in lines if l[0] <= pc), default=(0, 0))[1]
        print(f"   {line}: {text}")


for row in sys.stdin:
    row = row.rstrip()
    if re.match(r"^  \S.*;$", row) or row.startswith("Compiled from"):
        flush()
        method, code, lines = row.strip(), [], []
    elif m := re.match(r"^\s+(\d+): (invoke\w+|athrow|new \s*#)\s*(.*)$", row):
        code.append((int(m[1]), m[2].split()[0] + " " + re.sub(r"^.*// \w+ ?", "", m[3])))
    elif m := re.match(r"^\s+line (\d+): (\d+)$", row):
        lines.append((int(m[2]), int(m[1])))
flush()
