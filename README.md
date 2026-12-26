# SpotBugs in Rust

A port of the command line of SpotBugs 4.10.5. It aims for the same output as the Java original,
byte for byte: stdout, stderr, exit code and written files.

## Use

```
bash tools/build.sh          # target/release/spotbugs.exe
spotbugs -textui -low -xml:withMessages -output report.xml app.jar
```

- A JDK is still needed, because the classes under analysis refer to its classes. It is found
  through `JAVA_HOME`. The port has been compared with SpotBugs on Windows only: mostly on
  JDK 11, less on 25 and least on 17. The version matters, because newer ones order copied sets
  and print numbers differently. Set `JDK` to a directory to run the comparisons on another one.
- To replace an installation, put the executable into its `bin` folder, next to `lib`. Some output
  mentions the jars there.
- The other programs in `bin` are included. The name of the executable selects one: a copy named
  `fb`, `computeBugHistory`, `unionBugs` and so on behaves like that script. `fb analyze` and the
  other `fb` commands work as well.

## With Maven, Gradle and Ant, and without gaps

```
bash tools/build-jar.sh      # target/jar/spotbugs.jar, after tools/build.sh
```

This is the original `spotbugs.jar` with the executable inside. Put it in the place of the original,
in the `lib` of an installation or as the `com.github.spotbugs:spotbugs:4.10.5` artifact of a build.
Its main classes run the port, and go on in Java with whatever the port refuses: the window,
plugins, system properties of SpotBugs, own stylesheets, another language or time zone.

- Compared with the plugins 6.5.15 for Gradle and 4.10.5.0 for Maven, and with the `spotbugs` task
  for Ant 1.10.15. The other Ant tasks stay in Java.
- Programs that call SpotBugs as a library, such as Eclipse, get the Java code, as before.
- The executable is for the system it was built on. It is unpacked into `~/.spotbugs-rs`.
- `-Dspotbugs.rs.verbose=true` prints which of both did the work, `-Dspotbugs.rs=false` always uses
  Java.

## What the executable alone does not replace

These end with a message that starts with `spotbugs-rs:` and exit code 2, not with a wrong report:

- the graphical user interface
- detectors from third-party plugins, which are Java code
- the system properties of SpotBugs, `-pluginList`, `fb version -plugins`, stylesheets from the web

## Known differences

- **Order of some results.** Java orders some sets by the identity of its objects, which depends on
  the JVM. The same bugs, or the lines within one, can then come in another order. SARIF only
  shows the first line of a bug, so it can name another of two equally good lines. Imitating it would
  mean handing out hundreds of thousands of these identities in the exact order of one JVM version.
- **Damaged input.** For classes that no compiler produces, malformed reports and invalid XPath, the
  error text can differ. Java stack traces are imitated where they have been compared. The places
  that are known to be incomplete are marked `TODO` in the source.
- **Archives.** `rejarForAnalysis` does not write Zip64 entries or dates after 2038. JDK
  images made with `jlink --compress` cannot be read.

Times, memory use and the time stamps in a report differ between any two runs, also of the original.

## Speed

Best of three runs with `-textui -low` on 2026-12-26, with JDK 11 and other work on the machine.
`tools/compare-java-speed.py` repeats this; `tools/compare-speed.py` compares two builds of the port.

| Jar | Java: time, CPU, memory | Port: time, CPU, memory |
|---|---|---|
| `asm-9.11.jar` | 13.6 s, 67.6 s, 500 MB | 2.1 s, 2.1 s, 113 MB |
| `commons-io-2.22.0.jar` | 22.6 s, 116.9 s, 542 MB | 4.1 s, 4.0 s, 118 MB |
| `bcel-6.13.0.jar` | 29.6 s, 167.2 s, 573 MB | 6.7 s, 6.7 s, 166 MB |

## Checking it against the original

Needs the Java distribution in `oracle/spotbugs-4.10.5`. Results of Java are cached in
`oracle/cache`.

| Script | Compares |
|---|---|
| `tools/parity.sh <arguments>` | one command line |
| `tools/parity-all.sh <arguments>` | many jars |
| `tools/parity-modes.sh` | effort levels, relaxed mode, all detectors |
| `tools/parity-cases.sh tests/cli/<name>.cases` | command-line options |
| `tools/parity-launcher.sh`, `tools/parity-workflow.sh` | the scripts in `bin` |
| `tools/parity-jar.sh` | the jar, also what it leaves to Java |
| `tools/parity-gradle.sh <gradle>`, `tools/parity-maven.sh <mvn>`, `tools/parity-ant.sh` | the reports of the build plugins |
| `tools/regress.sh` | jars and command-line options, after a change |

`ORDER` in their output means that only the order described above differs. How detectors are ported
is described in `docs/porting-detectors.md`.
