"""Tells whether two XML or text reports differ only in what the JVM's identity hash codes decide.

Usage: py -3 tools/hash-order.py <expected> <actual>; exit code 0 if so.

The original keeps the places where a value is dereferenced in a HashSet<Location>. Their order
depends on how many objects the JVM hashed before, and it decides the order of the lines, which of
them is primary, where the variable is looked up, and with that the hash of the file's bugs.

A plain text report shows only one of the places, so compare the XML of the same input as well.
"""
import collections
import functools
import re
import sys

BUG = re.compile(r"  <BugInstance .*?</BugInstance>\n", re.S)
DEREFERENCE = re.compile(
    r"    <SourceLine (?:(?!>).)*role=\"SOURCE_LINE_(?:DEREF|RETURNED|STORED|INVOKED|NULL_CHECKED)\""
    r"(?:/>\n|>\n.*?    </SourceLine>\n)",
    re.S,
)
TEXT_PLACE = re.compile(
    r"(?m)(?<=  )(?:Dereferenced|Returned|Stored|Method invoked|Checked and found to be null) at .*$"
)
# FindImproperSynchronization and FindUnsatisfiedObligation hash objects without a hashCode method.
IDENTITY_ORDERED = re.compile(r"(?m)(?:^\w \w USBC: .*\n)+|(?:^\w \w OBL: .*\n)+")

UNUSED_FIELDS = re.compile(r"(?m)(?:^\w \w UuF: Unused field: .*\n)+")


def string_hash(text):
    units = memoryview(text.encode("utf-16-le")).cast("H")
    return functools.reduce(lambda value, unit: (value * 31 + unit) & 0xFFFFFFFF, units, 0)


def field_hash(line):
    """FieldOrMethodDescriptor.hashCode, up to what depends on the type, which the line lacks."""
    class_name, _, field = line.split(" ")[5].rpartition(".")
    return (string_hash(class_name.replace(".", "/")) * 31 + string_hash(field) * 31) & 0xFFFFFFFF


def ties_last(run):
    """Crowded buckets are trees, which order fields with equal hashes by identity hash code."""
    lines = run[0].splitlines(True)
    hashes = [field_hash(line) for line in lines]
    counts = collections.Counter(hashes)
    tied = [line for line, value in zip(lines, hashes) if counts[value] > 1]
    return "".join([line for line, value in zip(lines, hashes) if counts[value] == 1] + sorted(tied))


def normal_bug(match):
    bug = match[0]
    places = DEREFERENCE.findall(bug)
    # A single place can stand for several: the report leaves some out.
    if not places:
        return bug
    places = sorted(place.replace(' primary="true"', "") for place in places)
    bug = DEREFERENCE.sub(lambda _: places.pop(0), bug)
    return re.sub(r'(<LocalVariable [^>]*) pc="[^"]*"', r"\1", bug)


def normal(path):
    text = open(path, encoding="utf-8", newline="").read()
    if not text.startswith("<?xml"):
        text = UNUSED_FIELDS.sub(ties_last, TEXT_PLACE.sub("", text))
        return IDENTITY_ORDERED.sub(lambda run: "".join(sorted(run[0].splitlines(True))), text)
    text = re.sub(r' bugHash="[^"]*"', "", text)
    return BUG.sub(normal_bug, text)


sys.exit(0 if normal(sys.argv[1]) == normal(sys.argv[2]) else 1)
