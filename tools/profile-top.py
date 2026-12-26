"""Samples a program with a linker map, and lists the functions that take the most time.

Usage: py -3 tools/profile-top.py [-n count] [-callers text] <program> <map> <args...>
Works for Windows on x64, without the administrator rights that other profilers want.
"""
import bisect
import ctypes
import re
import subprocess
import sys
import time
from collections import Counter
from ctypes import wintypes as w

INTERVAL = 0.003
MAX_DEPTH = 120
IMAGE_AMD64 = 0x8664
CONTEXT_FULL = 0x10000B
CONTEXT_SIZE = 1232
RSP, RBP, RIP = 0x98, 0xA0, 0xF8

kernel = ctypes.WinDLL("kernel32", use_last_error=True)
dbghelp = ctypes.WinDLL("dbghelp", use_last_error=True)


class Address(ctypes.Structure):
    _fields_ = [("offset", ctypes.c_uint64), ("segment", w.WORD), ("mode", ctypes.c_int)]


class StackFrame(ctypes.Structure):
    _fields_ = [("pc", Address), ("ret", Address), ("frame", Address), ("stack", Address),
                ("backing", Address), ("table", ctypes.c_void_p), ("params", ctypes.c_uint64 * 4),
                ("far", w.BOOL), ("virtual", w.BOOL), ("reserved", ctypes.c_uint64 * 3),
                ("help", ctypes.c_byte * 256)]


class ThreadEntry(ctypes.Structure):
    _fields_ = [("size", w.DWORD), ("usage", w.DWORD), ("id", w.DWORD), ("owner", w.DWORD),
                ("priority", w.LONG), ("delta", w.LONG), ("flags", w.DWORD)]


for function, result, arguments in [
    (kernel.CreateToolhelp32Snapshot, w.HANDLE, [w.DWORD, w.DWORD]),
    (kernel.Thread32First, w.BOOL, [w.HANDLE, ctypes.c_void_p]),
    (kernel.Thread32Next, w.BOOL, [w.HANDLE, ctypes.c_void_p]),
    (kernel.OpenThread, w.HANDLE, [w.DWORD, w.BOOL, w.DWORD]),
    (kernel.CloseHandle, w.BOOL, [w.HANDLE]),
    (kernel.SuspendThread, w.DWORD, [w.HANDLE]),
    (kernel.ResumeThread, w.DWORD, [w.HANDLE]),
    (kernel.GetThreadContext, w.BOOL, [w.HANDLE, ctypes.c_void_p]),
    (kernel.GetThreadTimes, w.BOOL, [w.HANDLE] + [ctypes.c_void_p] * 4),
    (dbghelp.SymInitialize, w.BOOL, [w.HANDLE, ctypes.c_char_p, w.BOOL]),
    (dbghelp.SymGetModuleBase64, ctypes.c_uint64, [w.HANDLE, ctypes.c_uint64]),
    (dbghelp.StackWalk64, w.BOOL,
     [w.DWORD, w.HANDLE, w.HANDLE, ctypes.c_void_p, ctypes.c_void_p] + [ctypes.c_void_p] * 4),
]:
    function.restype, function.argtypes = result, arguments


def threads_of(pid):
    snapshot = kernel.CreateToolhelp32Snapshot(4, 0)
    entry = ThreadEntry(size=ctypes.sizeof(ThreadEntry))
    more = kernel.Thread32First(snapshot, ctypes.byref(entry))
    while more:
        if entry.owner == pid:
            yield entry.id
        more = kernel.Thread32Next(snapshot, ctypes.byref(entry))
    kernel.CloseHandle(snapshot)


def busiest_thread(pid, opened):
    def used(thread):
        times = [ctypes.c_uint64() for _ in range(4)]
        kernel.GetThreadTimes(thread, *map(ctypes.byref, times))
        return times[2].value + times[3].value

    for thread in threads_of(pid):
        if thread not in opened:
            opened[thread] = kernel.OpenThread(0x5A, False, thread)
    return max(opened.values(), key=used)


def stack_of(process, thread, context):
    """Addresses from the innermost frame outwards."""
    chain = []
    if kernel.SuspendThread(thread) == 0xFFFFFFFF:
        return chain
    try:
        ctypes.memset(context, 0, CONTEXT_SIZE)
        ctypes.c_uint32.from_address(context + 0x30).value = CONTEXT_FULL
        if not kernel.GetThreadContext(thread, context):
            return chain
        frame = StackFrame()
        for part, register in ((frame.pc, RIP), (frame.stack, RSP), (frame.frame, RBP)):
            part.offset, part.mode = ctypes.c_uint64.from_address(context + register).value, 3
        while len(chain) < MAX_DEPTH and dbghelp.StackWalk64(
            IMAGE_AMD64, process, thread, ctypes.byref(frame), context, None,
            dbghelp.SymFunctionTableAccess64, dbghelp.SymGetModuleBase64, None,
        ):
            chain.append(frame.pc.offset)
        return chain
    finally:
        kernel.ResumeThread(thread)


def read_map(path):
    base, rows = 0, []
    for line in open(path, encoding="utf-8", errors="replace"):
        if "Preferred load address is" in line:
            base = int(line.split()[-1], 16)
        found = re.match(r" 0001:[0-9a-f]+\s+(\S+)\s+([0-9a-f]{16})\s", line)
        if found:
            rows.append((int(found[2], 16) - base, readable(found[1])))
    return sorted(rows)


def readable(name):
    """The identifiers in a mangled name of Rust, without crates and hashes."""
    if not name.startswith("_R"):
        return name
    parts, at = [], 2
    number = re.compile(r"[sB][0-9a-zA-Z]*_")
    length = re.compile(r"(\d+)_?")
    while at < len(name):
        if found := number.match(name, at):
            at = found.end()
        elif found := length.match(name, at):
            at = found.end() + int(found[1])
            parts.append(name[found.end():at])
        else:
            at += 1
    dull = {"core", "alloc", "std", "spotbugs", "hashbrown", "fancy_regex"}
    return "::".join(part for part in parts if part not in dull)[:110] or name


def main():
    arguments, count, wanted = sys.argv[1:], 45, None
    while arguments[0] in ("-n", "-callers"):
        if arguments[0] == "-n":
            count = int(arguments[1])
        else:
            wanted = arguments[1]
        arguments = arguments[2:]
    program, map_path, *rest = arguments
    rows = read_map(map_path)
    starts = [row[0] for row in rows]

    started = time.time()
    child = subprocess.Popen([program, *rest], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    process = int(child._handle)
    memory = ctypes.create_string_buffer(CONTEXT_SIZE + 16)
    context = (ctypes.addressof(memory) + 15) & ~15
    time.sleep(0.05)
    dbghelp.SymInitialize(process, None, True)
    opened, samples, thread, main_base = {}, [], None, 0
    while child.poll() is None:
        if len(samples) % 64 == 0 or thread is None:
            thread = busiest_thread(child.pid, opened)
            # Zero once the program ends.
            main_base = main_base_of(process) or main_base
        samples.append(stack_of(process, thread, context))
        time.sleep(INTERVAL)
    seconds = time.time() - started

    def name_of(address):
        offset = address - main_base
        if 0 <= offset < starts[-1] + 0x10000:
            return rows[bisect.bisect_right(starts, offset) - 1][1]
        return "(system library)"

    own, total, callers = Counter(), Counter(), Counter()
    samples = [[name_of(address) for address in chain] for chain in samples if chain]
    for chain in samples:
        own[chain[0]] += 1
        total.update(set(chain))
        at = next((i for i, name in enumerate(chain) if wanted and wanted in name), None)
        if at is not None:
            callers[" < ".join(chain[at:at + 5])] += 1
    print(f"{len(samples)} samples in {seconds:.1f} s")
    lists = [("callers", callers)] if wanted else [("own time", own), ("with callees", total)]
    for title, counter in lists:
        print(f"--- {title}")
        for name, hits in counter.most_common(count):
            print(f"{100 * hits / len(samples):5.1f}%  {name}")


def main_base_of(process):
    psapi = ctypes.WinDLL("psapi")
    modules, needed = (ctypes.c_uint64 * 1)(), w.DWORD()
    psapi.EnumProcessModules(w.HANDLE(process), modules, 8, ctypes.byref(needed))
    return modules[0]


main()
