# spotbugs-rs

[![CI](https://github.com/Hexay/spotbugs-rs/actions/workflows/ci.yml/badge.svg)](https://github.com/Hexay/spotbugs-rs/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/Hexay/spotbugs-rs)](https://github.com/Hexay/spotbugs-rs/releases/latest)
[![License](https://img.shields.io/badge/license-LGPL--2.1--or--later-blue.svg)](LICENSE)

An unofficial Rust port of [SpotBugs](https://spotbugs.github.io/) 4.10.5, which finds bugs in Java programs.

- **Fast.** About 3 to 5 times faster than SpotBugs, with a tenth of the CPU time and a third of the memory.
- **Drop-in.** The same options, filters and report formats. Change one line in Gradle or Maven.
- **Exact.** Reports are compared with SpotBugs byte for byte. [What can differ](docs/parity.md) is mostly the
  order of some results.
- **Safe fallback.** With the drop-in jar, whatever is not ported, such as plugins, runs the original Java code.

<p align="center">
  <img src="docs/assets/speed.svg" width="720"
       alt="Seconds to analyze a jar. Guava: SpotBugs 30.7, spotbugs-rs 10.4. Spring Core: 22.9 and 7.5. Jackson Databind: 25.0 and 7.8. Commons Lang: 14.9 and 3.2.">
</p>

## Quick start

A JDK or JRE (11 or later) must be installed, because the analysis reads its classes.

**Linux and macOS**

```bash
curl -fsSL https://raw.githubusercontent.com/Hexay/spotbugs-rs/master/install.sh | bash
```

**Windows** (PowerShell)

```powershell
irm https://raw.githubusercontent.com/Hexay/spotbugs-rs/master/install.ps1 | iex
```

Then:

```bash
spotbugs -textui app.jar
spotbugs -textui -html -output report.html app.jar
```

All [options of SpotBugs](https://spotbugs.readthedocs.io/en/stable/running.html) work the same.

## Gradle

Keep the SpotBugs plugin, and add the repository and the version to `build.gradle`:

```groovy
repositories {
    mavenCentral()
    maven { url = 'https://hexay.github.io/spotbugs-rs/maven' }
}

spotbugs {
    toolVersion = '4.10.5-rs.0.1.0'
}
```

## Maven

Keep the SpotBugs plugin, and replace the version of SpotBugs that it uses in `pom.xml`:

```xml
<pluginRepositories>
  <pluginRepository>
    <id>spotbugs-rs</id>
    <url>https://hexay.github.io/spotbugs-rs/maven</url>
  </pluginRepository>
</pluginRepositories>

<!-- in <build><plugins> -->
<plugin>
  <groupId>com.github.spotbugs</groupId>
  <artifactId>spotbugs-maven-plugin</artifactId>
  <version>4.10.5.0</version>
  <dependencies>
    <dependency>
      <groupId>com.github.spotbugs</groupId>
      <artifactId>spotbugs</artifactId>
      <version>4.10.5-rs.0.1.0</version>
    </dependency>
  </dependencies>
</plugin>
```

## GitHub Actions

```yaml
- uses: Hexay/spotbugs-rs@v0.1.0
- run: spotbugs -textui -sarif -output spotbugs.sarif app.jar
```

## Other ways to install

| | |
|---|---|
| Homebrew (not for Intel Macs) | `brew tap hexay/spotbugs-rs https://github.com/Hexay/spotbugs-rs`<br>`brew install hexay/spotbugs-rs/spotbugs-rs` |
| Scoop | `scoop bucket add spotbugs-rs https://github.com/Hexay/spotbugs-rs`<br>`scoop install spotbugs-rs/spotbugs-rs` |
| Docker | `docker run --rm -v "$PWD:/work" ghcr.io/hexay/spotbugs-rs -textui app.jar` |
| Cargo | `cargo install --git https://github.com/Hexay/spotbugs-rs` |
| Ant and existing installations | Replace `lib/spotbugs.jar` with the `spotbugs.jar` of the [latest release](https://github.com/Hexay/spotbugs-rs/releases/latest) |

Executables are available for Linux (x86-64, ARM), macOS (Intel, Apple silicon) and Windows (x86-64).

## Performance

<p align="center">
  <img src="docs/assets/cpu.svg" width="720"
       alt="CPU seconds to analyze a jar. Guava: SpotBugs 98.7, spotbugs-rs 10.4. Spring Core: 74.5 and 7.5. Jackson Databind: 80.9 and 7.8. Commons Lang: 50.0 and 3.2.">
</p>

| Jar | Time | CPU time | Peak memory |
|---|---:|---:|---:|
| guava-33.3.1-jre | 30.7 → 10.4 s | 98.7 → 10.4 s | 747 → 243 MB |
| spring-core-6.2.1 | 22.9 → 7.5 s | 74.5 → 7.5 s | 726 → 230 MB |
| jackson-databind-2.18.2 | 25.0 → 7.8 s | 80.9 → 7.8 s | 737 → 202 MB |
| commons-lang3-3.17.0 | 14.9 → 3.2 s | 50.0 → 3.2 s | 666 → 162 MB |

SpotBugs → spotbugs-rs, median of 5 runs of `spotbugs -textui -low` on a GitHub-hosted runner with 4 CPUs.
SpotBugs ran with the memory limit of its own script, 768 MB. The drop-in jar also has to start Java.
[Raw data](docs/assets/speed.json), [script](tools/bench.py).

## Good to know

- The executable has no graphical interface and cannot load plugins such as FindSecBugs. It says so instead of
  writing an incomplete report. The drop-in jar runs them with the original code.
- Add `-Dspotbugs.rs.verbose=true` to the JVM arguments to see whether the drop-in jar used the port, and
  `-Dspotbugs.rs=false` to turn it off.
- Bugs of SpotBugs are ported too, so that results stay the same.

More: [what is the same and what is not](docs/parity.md), [contributing](CONTRIBUTING.md).

## License

LGPL 2.1 or later, like SpotBugs, see [NOTICE.md](NOTICE.md). This is an independent project that is not
affiliated with or endorsed by the SpotBugs project.
