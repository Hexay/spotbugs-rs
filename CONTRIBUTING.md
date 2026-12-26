# Contributing

## Layout

```
src/            the port: classpath, cfg, dataflow, detect (one file per detector), report, workflow (other programs)
java/           what makes the drop-in jar: NativePort starts the executable, BuildJar puts both into spotbugs.jar
resources/      data of SpotBugs that is embedded in the executable
tests/          tests, and tests/cli with the command lines that are compared with SpotBugs
tools/          comparisons, benchmarks and release scripts
docs/           how detectors are ported, known differences
```

## Setup

Needs Rust, a C compiler, JDK 11 in `JAVA_HOME` and on `PATH`, and Python 3. The scripts run on Linux, in
Git Bash, and on macOS with GNU coreutils, sed and a current bash.

```bash
tools/fetch-oracle.sh        # SpotBugs 4.10.5 to compare with, its source and test cases
cargo build --release
cargo test --release
```

## Comparing with SpotBugs

What Java prints is cached in `oracle/cache`, so only the first run is slow.

| Script | Compares |
|---|---|
| `tools/parity.sh <arguments>` | one command line |
| `tools/parity-all.sh <arguments>` | many jars |
| `tools/parity-cases.sh tests/cli/<name>.cases` | command-line options |
| `tools/parity-modes.sh` | effort levels, relaxed mode, all detectors |
| `tools/parity-launcher.sh`, `tools/parity-workflow.sh` | the programs in `bin` |
| `tools/parity-jar.sh` | the drop-in jar, also what it leaves to Java (after `tools/build-jar.sh`) |
| `tools/parity-gradle.sh`, `tools/parity-maven.sh`, `tools/parity-ant.sh` | the reports of the build plugins |
| `tools/parity-ci.sh` | what CI compares |

`ORDER` means that only the order differs that the JVM decides, see [docs/parity.md](docs/parity.md).
Set `JDK` to the directory of another JDK to compare on that one.

A change must not make any of these worse. How to port a detector is in
[docs/porting-detectors.md](docs/porting-detectors.md).

## Benchmark

The workflow Benchmark runs `tools/bench.py`. Save its result as `docs/assets/speed.json` and draw the
chart with `python3 tools/make-chart.py docs/assets/speed.json docs/assets/speed.svg`, which also prints
the table for the README.

## Releasing

Set the version in `Cargo.toml` and in the README, let CI pass, then push a tag such as `v0.1.0`. The workflow Release builds the
executables, the jar and the container image, and updates the Maven repository (branch `gh-pages`), the
Homebrew formula and the Scoop manifest. The workflow Installation then tries every way to install it.
