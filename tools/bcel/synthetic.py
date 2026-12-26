"""A jar of small classes, one per attribute and constant kind, each cut and changed everywhere.

synthetic.py <out.jar> <values per byte>
"""
import random
import struct
import sys
import zipfile


def u1(*v): return bytes(x & 255 for x in v)
def u2(*v): return b"".join(struct.pack(">H", x & 0xFFFF) for x in v)
def u4(v): return struct.pack(">I", v & 0xFFFFFFFF)


NAMES = ("SourceFile ConstantValue Code Exceptions LineNumberTable LocalVariableTable InnerClasses Synthetic "
         "Deprecated PMGClass Signature StackMap RuntimeVisibleAnnotations RuntimeInvisibleAnnotations "
         "RuntimeVisibleParameterAnnotations RuntimeInvisibleParameterAnnotations AnnotationDefault "
         "LocalVariableTypeTable EnclosingMethod StackMapTable BootstrapMethods MethodParameters Module "
         "ModulePackages ModuleMainClass NestHost NestMembers Record PermittedSubclasses Other").split()

# 1 A, 2 class A, 3 B, 4 class B, 5.. one of each kind, then the wide ones
CONSTANTS = [
    u1(1) + u2(1) + b"A", u1(7) + u2(1), u1(1) + u2(1) + b"B", u1(7) + u2(3),
    u1(3) + u4(-7), u1(4) + struct.pack(">f", 1.1e10), u1(8) + u2(1), u1(9) + u2(2, 12), u1(10) + u2(2, 12),
    u1(11) + u2(2, 12), u1(1) + u2(9) + b"a\xc3\xa9\xe2\x82\xac\xc0\x80z", u1(12) + u2(1, 3), u1(15, 6) + u2(9), u1(16) + u2(1),
    u1(17) + u2(0, 12), u1(18) + u2(0, 12), u1(19) + u2(1), u1(20) + u2(1),
    u1(5) + struct.pack(">q", -5), u1(6) + struct.pack(">d", 1e-5)]
FIRST_NAME = 23


def pool():
    items = CONSTANTS + [u1(1) + u2(len(n)) + n.encode() for n in NAMES]
    return u2(len(items) + 3) + b"".join(items)


def attr(name, content, length=None):
    return u2(FIRST_NAME + NAMES.index(name)) + u4(len(content) if length is None else length) + content


def klass(attributes=(), fields=(), methods=(), this=2, parent=4, interfaces=(4,), flags=0x21):
    member = lambda attrs: u2(1, 1, 3, len(attrs)) + b"".join(attrs)
    return (b"\xca\xfe\xba\xbe" + u2(0, 55) + pool() + u2(flags, this, parent, len(interfaces), *interfaces)
            + u2(len(fields)) + b"".join(map(member, fields)) + u2(len(methods)) + b"".join(map(member, methods))
            + u2(len(attributes)) + b"".join(attributes))


ANNOTATION = u2(1, 5, 1) + b"I" + u2(5) + u2(1) + b"e" + u2(1, 1) + u2(1) + b"c" + u2(1) + u2(1) + b"@" \
    + u2(1, 1, 1) + b"s" + u2(1) + u2(1) + b"[" + u2(2) + b"Z" + u2(5) + b"[" + u2(0)
FRAMES = u2(8) + u1(3, 64, 1, 65, 7) + u2(2) + u1(247) + u2(1) + u1(8) + u2(1) + u1(249) + u2(1) + u1(251) + u2(1) \
    + u1(253) + u2(1) + u1(1, 7) + u2(2) + u1(255) + u2(1, 2) + u1(0, 7) + u2(2) + u2(1) + u1(8) + u2(0)
MODULE = u2(17, 0, 0, 1, 17, 0, 0, 1, 18, 0, 1, 17, 1, 18, 0, 1, 17, 2, 2, 4, 1, 2, 1, 4)


def code(attributes=(), size=3):
    return attr("Code", u2(1, 1) + u4(size) + b"\0" * size + u2(1, 0, 1, 2, 0, len(attributes)) + b"".join(attributes))


SIMPLE = {
    "SourceFile": u2(1), "ConstantValue": u2(5), "Exceptions": u2(2, 2, 4), "LineNumberTable": u2(2, 0, 1, 1, 2),
    "LocalVariableTable": u2(1, 0, 1, 1, 3, 0), "LocalVariableTypeTable": u2(1, 0, 1, 1, 3, 0),
    "InnerClasses": u2(1, 2, 4, 1, 0), "Synthetic": b"", "Deprecated": b"", "PMGClass": u2(1, 2), "Signature": u2(1),
    "StackMap": u2(0), "RuntimeVisibleAnnotations": u2(1) + ANNOTATION, "RuntimeInvisibleAnnotations": u2(1) + ANNOTATION,
    "RuntimeVisibleParameterAnnotations": u1(1) + u2(1) + ANNOTATION,
    "RuntimeInvisibleParameterAnnotations": u1(1) + u2(1) + ANNOTATION, "AnnotationDefault": b"[" + u2(1) + b"s" + u2(1),
    "EnclosingMethod": u2(2, 12), "StackMapTable": FRAMES, "BootstrapMethods": u2(1, 13, 2, 5, 5),
    "MethodParameters": u1(2) + u2(1, 0, 1, 0), "Module": MODULE, "ModulePackages": u2(1, 18), "ModuleMainClass": u2(2),
    "NestHost": u2(2), "NestMembers": u2(1, 2), "PermittedSubclasses": u2(1, 2), "Other": b"xyz",
}
SIMPLE["Record"] = u2(1, 1, 3, 1) + attr("Signature", u2(1))


def nested(name, depth):
    if name == "Code":
        inner = code()
        for _ in range(depth - 1):
            inner = code([inner])
        return inner
    if name == "Record":
        inner = attr("Synthetic", b"")
        for _ in range(depth - 1):
            inner = attr("Record", u2(1, 1, 3, 1) + inner)
        return inner
    step = {"@": b"@" + u2(1, 1, 1), "[": b"[" + u2(1)}[name]
    return attr("AnnotationDefault", step * depth + b"I" + u2(5))


def main(target, per_byte):
    rng = random.Random(1)
    attributes = [attr(n, c) for n, c in SIMPLE.items()]
    bases = {n: klass([attr(n, c)]) for n, c in SIMPLE.items()}
    bases["Code"] = klass(methods=[[code([attr(n, SIMPLE[n]) for n in ("LineNumberTable", "StackMapTable")])]])
    bases["Field"] = klass(fields=[[attributes[1]], []], methods=[[], [attr("SourceFile", u2(1))]])
    bases["All"] = klass(attributes)
    start = 10 + len(pool()) - 2
    with zipfile.ZipFile(target, "w", zipfile.ZIP_DEFLATED) as jar:
        put = lambda name, data: jar.writestr(name + ".class", data)
        for name, data in bases.items():
            put(name, data)
            for at in range(start if name != "All" else 0, len(data)):
                put(f"{name}/cut{at}", data[:at])
                values = {0, 1, 255, 128, data[at] ^ 1} if name != "All" else set()
                for value in sorted(values | {rng.randrange(256) for _ in range(per_byte)}):
                    put(f"{name}/at{at}-{value}", data[:at] + bytes([value]) + data[at + 1:])
            put(f"{name}/trailing", data + b"xx")
        for name, content in SIMPLE.items():
            for length in (-1, -2147483648, 1000000, 1000001, 2147483647, 5):
                put(f"length/{name}{length}", klass([attr(name, content, length)]))
        put("length/large", klass([attr("Other", b"\0" * 1000000)]))
        put("length/larger", klass([attr("Other", b"\0" * 1000001)]))
        for index in range(60):
            put(f"this/{index}", klass(this=index))
            put(f"parent/{index}", klass(parent=index))
            put(f"interface/{index}", klass(interfaces=(2, index)))
            for name in ("SourceFile", "Signature", "ConstantValue"):
                put(f"{name}/index{index}", klass([attr(name, u2(index))]))
            put(f"EnclosingMethod/index{index}", klass([attr("EnclosingMethod", u2(index, 70))]))
            put(f"name/{index}", klass([u2(index) + u4(2) + u2(1)]))
        for size in (0, 65535, 65536, 65537, -1):
            put(f"code/{size}", klass(methods=[[code(size=size) if size >= 0 else attr("Code", u2(1, 1) + u4(-1))]]))
        for flags in (0x210, 0x410, 0x610, 0x200, 0x400, 0x10):
            put(f"flags/{flags}", klass(flags=flags))
        for name in ("Code", "Record", "@", "["):
            for depth in (1, 63, 64, 65, 254, 255, 256, 300):
                put(f"nested/{'A' if name in '@[' else name}{ord(name[0])}-{depth}", klass([nested(name, depth)]))


main(sys.argv[1], int(sys.argv[2]))
