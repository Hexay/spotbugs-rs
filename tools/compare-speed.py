"""Compares builds of the port by CPU cycles and peak memory, which other programs hardly affect.

Usage: py -3 tools/compare-speed.py <runs> <program>... -- <args...>
Runs the programs in turns and shows the best run of each. Also says whether the output differs.
"""
import ctypes
import hashlib
import subprocess
import sys
import time
from ctypes import wintypes as w


class Memory(ctypes.Structure):
    _fields_ = [("size", w.DWORD), ("faults", w.DWORD)] + [
        (name, ctypes.c_size_t)
        for name in ("peak", "now", "q1", "q2", "q3", "q4", "pagefile", "peak_pagefile")
    ]


def measure(program, arguments):
    started = time.time()
    done = subprocess.Popen([program, *arguments], stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    output = done.communicate()[0]
    seconds = time.time() - started
    handle = w.HANDLE(int(done._handle))
    cycles, memory = ctypes.c_uint64(), Memory(size=ctypes.sizeof(Memory))
    ctypes.windll.kernel32.QueryProcessCycleTime(handle, ctypes.byref(cycles))
    ctypes.windll.psapi.GetProcessMemoryInfo(handle, ctypes.byref(memory), memory.size)
    return cycles.value / 1e9, seconds, memory.peak / 2**20, hashlib.sha1(output).hexdigest()[:8]


runs = int(sys.argv[1])
split = sys.argv.index("--")
programs, arguments = sys.argv[2:split], sys.argv[split + 1:]
results = {program: [] for program in programs}
for _ in range(runs):
    for program in programs:
        results[program].append(measure(program, arguments))
first = min(results[programs[0]])[0]
for program, rows in results.items():
    cycles, seconds, peak, output = min(rows)
    name = program.replace("\\", "/").split("/")[-1]
    print(f"{name:24} {cycles:7.1f} Gcycles  {first / cycles:4.2f}x  best {min(r[1] for r in rows):5.1f} s"
          f"  peak {peak:4.0f} MB  output {output}")
