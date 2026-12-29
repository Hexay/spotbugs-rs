"""Compares the port with saved results of Java for many jars. Called by parity-all.sh.

Does what parity.sh and mask.sh do, without the dozens of processes that make those slow on Windows.
It only decides that results are equal, and lets Java make those that are missing; everything else is
left to parity.sh.
Usage: py -3 tools/parity-all.py <root> <oracle> <out> <port> <jobs> <file with jars> <args...>
"""
import hashlib
import os
import re
import subprocess
import sys
import threading
import time
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
from contextlib import nullcontext
from pathlib import Path

root, oracle, out, port, jobs, jar_list, *arguments = sys.argv[1:]
native_root = str(Path(root)).replace("\\", "/")
# Not just "bash", which can be the one of the Linux subsystem.
bash = os.environ["BASH_PROGRAM"]
# As in parity.sh, another Java than the usual one.
jdk = os.environ.get("JDK")
release = b""
if jdk:
    os.environ["JAVA_HOME"] = jdk
    release = Path(jdk, "release").read_bytes()
# Two of them do not fit into the memory of a small machine, see one-jvm.sh.
one_java = nullcontext() if os.environ.get("MANY_JVMS") else threading.Lock()


def cache_key(jar):
    """The same as in parity.sh, for arguments of which only the jar is a file."""
    with open(jar, "rb") as file:
        content = hashlib.file_digest(file, "sha1").hexdigest()
    lines = ["line ends kept", *arguments, jar, f"{content} *-"]
    return hashlib.sha1("".join(line + "\n" for line in lines).encode() + release).hexdigest()


def edit_lines(marker, pattern, new, text, count=0):
    if not re.search(marker, text):
        return text
    lines = text.split(b"\n")
    return b"\n".join(
        re.sub(pattern, new, line, count=count) if re.search(marker, line) else line for line in lines
    )


def mask(text, started_ms):
    """mask.sh"""
    first = re.search(rb'<BugCollection .* timestamp="([0-9]+)"', text)
    if first and int(first[1]) >= started_ms:
        text = edit_lines(rb"<(BugCollection|FindBugsSummary) ", rb' timestamp="[^"]*"', b' timestamp="now"', text, 1)
    text = re.sub(rb"(?m)^.*<ClassProfile .*\n", b"", text)
    text = edit_lines(rb"<BugCollection ", rb' analysisTimestamp="[^"]*"', b' analysisTimestamp="*"', text, 1)
    text = edit_lines(
        rb"<FindBugsSummary ",
        rb' (cpu_seconds|clock_seconds|peak_mbytes|alloc_mbytes|gc_seconds)="[^"]*"', rb' \1="*"', text)
    text = re.sub(
        rb"(?m)^[A-Z][a-z]{2} [0-9]{1,2}, [0-9]{4},? [0-9]{1,2}:[0-9]{2}:[0-9]{2}(?:.|\xe2\x80\xaf)[AP]M (edu\.umd)",
        rb"LOGTIME \1", text)
    text = re.sub(rb"([\\/]spotbugs)[0-9]+\.zip", rb"\1*.zip", text)
    plain = native_root.encode()
    text = text.replace(plain, b"@ROOT@")
    # Two backslashes in JSON.
    return re.sub(re.escape(plain).replace(b"/", rb"\\{1,2}"), b"@ROOT@", text)


def run(program, jar, who):
    """The masked results by the names that they have in the cache."""
    started = time.time()
    done = subprocess.run([*program, *arguments, jar], stdin=subprocess.DEVNULL, capture_output=True)
    with open(f"{out}/times", "a", encoding="utf-8") as times:
        times.write(f"{time.time() - started:7.1f} s  {who} {jar}\n")
    streams = {"stdout": done.stdout, "stderr": done.stderr}
    masked = {name: mask(text, int(started) * 1000) for name, text in streams.items()}
    return {"exit": b"%d\n" % done.returncode, **masked}


def run_java(jar, entry):
    """Fills a cache entry. The virtual machine is started as in parity.sh."""
    heap = f"-Xmx{os.environ.get('ORACLE_HEAP', '1g')}"
    core = f"{oracle}/spotbugs-4.10.5/lib/spotbugs.jar"
    java = [f"{jdk}/bin/java" if jdk else "java", heap, "-XX:TieredStopAtLevel=1", "-XX:+UseSerialGC", "-jar", core]
    with one_java:
        results = run(java, jar, "java")
    if any(b"OutOfMemoryError" in text for text in results.values()):
        return
    partial = Path(f"{entry}.partial.{os.getpid()}")
    (partial / "files").mkdir(parents=True, exist_ok=True)
    for name, text in results.items():
        (partial / name).write_bytes(text)
    # Windows refuses to rename a directory while a virus scanner reads it.
    for _ in range(20):
        try:
            partial.rename(entry)
            return
        except PermissionError:
            time.sleep(0.5)


def is_equal(jar, kinds):
    expected = Path(oracle, "cache", cache_key(jar))
    if not expected.exists() and not any("=" in argument for argument in arguments):
        run_java(jar, expected)
    if not (expected / "exit").exists() or any((expected / "files").glob("*")):
        return False
    results = run([port], jar, "port")
    kinds.update(re.findall(rb'<BugInstance type="([A-Za-z0-9_]+)"', results["stdout"]))
    return all((expected / name).read_bytes() == text for name, text in results.items())


def compare(jar):
    kinds = Counter()
    name = jar.split("/")[-1]
    if is_equal(jar, kinds):
        return f"PASS {name}", kinds
    script = [f"{root}/tools/parity-all.sh", "--one", jar, *arguments]
    # The scripts below rely on Git Bash to convert paths, which parity-all.sh turned off.
    environment = {k: v for k, v in os.environ.items() if k != "MSYS2_ARG_CONV_EXCL"}
    done = subprocess.run([bash, *script], stdin=subprocess.DEVNULL, capture_output=True, text=True,
                          encoding="utf-8", errors="replace", env=environment)
    return done.stdout.rstrip("\n") or f"FAIL {name}\n     {done.stderr[:500]}", kinds


all_kinds, verdicts = Counter(), Counter()
jars = Path(jar_list).read_text(encoding="utf-8").split("\n")
with ThreadPoolExecutor(int(jobs)) as pool:
    for report, found in pool.map(compare, [jar for jar in jars if jar]):
        print(report, flush=True)
        verdicts[report.split(" ")[0]] += 1
        all_kinds.update(found)
for kind, count in sorted(all_kinds.items()):
    print(f"{count:7} {kind.decode()}")
failed = sum(count for verdict, count in verdicts.items() if verdict not in ("PASS", "ORDER"))
print(f"{verdicts['PASS']} passed, {verdicts['ORDER']} in another order, {failed} failed")
sys.exit(failed > 0)
