"""Damages every nth class of a jar, to compare how unreadable or invalid classes are reported.

Usage: py -3 tools/damage-classes.py <kind> <every> <seed> <in.jar> <out.jar>
Prints what was done to which class. The same arguments always give the same jar.

Kinds:
  cut       the file ends early
  constant  one byte of the constant pool changes
  body      one byte after the constant pool changes
  code      one byte of the instructions of a method changes
"""
import random
import struct
import sys
import zipfile

CONSTANT_SIZES = {3: 5, 4: 5, 5: 9, 6: 9, 7: 3, 8: 3, 9: 5, 10: 5, 11: 5, 12: 5, 15: 4, 16: 3, 17: 5,
                  18: 5, 19: 3, 20: 3}
FIXED_TIME = (2020, 1, 1, 0, 0, 0)


def u16(data, at):
    return struct.unpack_from(">H", data, at)[0]


def u32(data, at):
    return struct.unpack_from(">I", data, at)[0]


def read_constants(data):
    """The texts by index, and where the constant pool ends."""
    texts, at, index = {}, 10, 1
    while index < u16(data, 8):
        tag = data[at]
        if tag == 1:
            length = u16(data, at + 1)
            texts[index] = data[at + 3:at + 3 + length]
            at += 3 + length
        else:
            at += CONSTANT_SIZES[tag]
        index += 2 if tag in (5, 6) else 1
    return texts, at


def code_ranges(data):
    """Where the instructions of each method are."""
    texts, at = read_constants(data)
    at += 8 + 2 * u16(data, at + 6)
    for is_method in (False, True):
        count = u16(data, at)
        at += 2
        for _ in range(count):
            attributes = u16(data, at + 6)
            at += 8
            for _ in range(attributes):
                if is_method and texts.get(u16(data, at)) == b"Code":
                    start = at + 14
                    yield start, start + u32(data, at + 10)
                at += 6 + u32(data, at + 2)


def damaged(kind, data, rng):
    end_of_constants = read_constants(data)[1]
    if kind == "cut":
        length = rng.randrange(len(data))
        return data[:length], f"cut to {length} of {len(data)} bytes"
    if kind == "code":
        ranges = [r for r in code_ranges(data) if r[1] > r[0]]
        if not ranges:
            return None
        bounds = rng.choice(ranges)
    else:
        bounds = (10, end_of_constants) if kind == "constant" else (end_of_constants, len(data))
    at = rng.randrange(*bounds)
    value = (data[at] + rng.randrange(1, 256)) % 256
    return data[:at] + bytes([value]) + data[at + 1:], f"byte {at}: {data[at]} -> {value}"


def main(kind, every, seed, source, target):
    rng = random.Random(f"{kind} {seed}")
    count = 0
    with zipfile.ZipFile(source) as old, zipfile.ZipFile(target, "w", zipfile.ZIP_DEFLATED) as new:
        for name in old.namelist():
            data = old.read(name)
            if name.endswith(".class") and not name.endswith("-info.class"):
                count += 1
                result = damaged(kind, data, rng) if count % int(every) == 0 else None
                if result:
                    data, what = result
                    print(f"{name}: {what}")
            new.writestr(zipfile.ZipInfo(name, FIXED_TIME), data)


main(*sys.argv[1:])
