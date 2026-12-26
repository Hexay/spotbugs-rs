"""Times SpotBugs on Java, with the settings of its own script, against the port.

Usage: python3 tools/bench.py <out.json> [runs]   (needs JAVA_HOME and tools/fetch-oracle.sh)
Runs both in turns on jars from Maven Central, and fails if more than 5% of the bugs differ.
tools/make-chart.py draws the result.
"""
import datetime
import json
import os
import platform
import statistics
import subprocess
import sys
import tempfile
import time
import urllib.request
from collections import Counter
from pathlib import Path

from child_usage import measure

ROOT = Path(__file__).resolve().parent.parent
WINDOWS = os.name == "nt"
JARS = [
    "com/google/guava/guava/33.3.1-jre/guava-33.3.1-jre.jar",
    "org/springframework/spring-core/6.2.1/spring-core-6.2.1.jar",
    "com/fasterxml/jackson/core/jackson-databind/2.18.2/jackson-databind-2.18.2.jar",
    "org/apache/commons/commons-lang3/3.17.0/commons-lang3-3.17.0.jar",
]


def fetch(path):
    target = ROOT / "target/bench" / Path(path).name
    if not target.exists():
        target.parent.mkdir(parents=True, exist_ok=True)
        urllib.request.urlretrieve(f"https://repo1.maven.org/maven2/{path}", target)
    return target


def processor():
    if Path("/proc/cpuinfo").exists():
        names = [line for line in Path("/proc/cpuinfo").read_text().splitlines() if "model name" in line]
        if names:
            return names[0].split(":", 1)[1].strip()
    return platform.processor() or platform.machine()


def java_version(java):
    text = subprocess.run([java, "-version"], capture_output=True, text=True).stderr
    return text.split('"')[1]


def run(command):
    with tempfile.TemporaryFile() as out:
        result = measure(command, out)
        out.seek(0)
        return result, out.read()


def main(target, runs="5"):
    java = str(Path(os.environ["JAVA_HOME"], "bin", "java"))
    jar = ROOT / "oracle/spotbugs-4.10.5/lib/spotbugs.jar"
    programs = {
        "java": [java, "-Xmx768m", "-jar", str(jar)],
        "port": [str(ROOT / "target/release" / ("spotbugs.exe" if WINDOWS else "spotbugs"))],
    }
    results = {}
    for path in JARS:
        file = fetch(path)
        times, outputs = {name: [] for name in programs}, {}
        for _ in range(int(runs)):
            for name, command in programs.items():
                usage, output = run([*command, "-textui", "-low", str(file)])
                times[name].append(usage)
                outputs[name] = output
        # A few lines are up to the JVM, see docs/parity.md.
        lines = {name: Counter(output.split(b"\n")) for name, output in outputs.items()}
        differing = sum(((lines["java"] - lines["port"]) + (lines["port"] - lines["java"])).values())
        bugs = outputs["java"].count(b"\n")
        medians = {
            name: {key: statistics.median(usage[key] for usage in usages) for key in usages[0]}
            for name, usages in times.items()
        }
        results[file.stem] = {
            "bugs": bugs, "differing_lines": differing, "median": medians, "runs": times,
        }
        print(file.name, bugs, "bugs,", differing, "differing lines", json.dumps(medians), flush=True)
    report = {
        "date": datetime.date.today().isoformat(), "runs": int(runs), "processor": processor(),
        "cpus": os.cpu_count(), "system": f"{platform.system()} {platform.machine()}",
        "java": java_version(java), "jars": results,
    }
    Path(target).write_text(json.dumps(report, indent=1) + "\n")
    sys.exit(any(result["differing_lines"] > result["bugs"] * 0.05 for result in results.values()))


main(*sys.argv[1:])
