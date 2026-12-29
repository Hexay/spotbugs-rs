# What is the same, and what is not

spotbugs-rs aims for the output of SpotBugs 4.10.5 byte for byte: stdout, stderr, exit code and written
files, in every report format. Where SpotBugs has a bug, the port has it too.

## Known differences

- **Order of some results.** Java orders some sets by the identity of its objects, which depends on the
  JVM. The same bugs, or the lines within one, can then come in another order. SARIF and plain text show
  only one line of a bug, so they can name another of two equally good ones.
- **Bugs that SpotBugs itself does not always find.** For the same reason its list of bugs can change
  between JVMs or options. Guava 33.3.1 has 1377 or 1398 depending on `-XX:hashCode` on Java 17, all of the
  difference in `NP_PARAMETER_MUST_BE_NONNULL_BUT_MARKED_AS_NULLABLE`. The port reports the same 1398 bugs as
  SpotBugs does with `-XX:hashCode=0`.
- **Damaged input.** For classes that no compiler produces, malformed reports and invalid XPath, the error
  text can differ.
- **Archives.** `rejarForAnalysis` does not write Zip64 entries or dates after 2038. JDK images made with
  `jlink --compress` cannot be read.

Times, memory use and time stamps in a report differ between any two runs, also of the original.

## What stays with Java

The drop-in `spotbugs.jar` passes these on to the original code that it contains. The executable alone
ends with a message that starts with `spotbugs-rs:` and exit code 2, not with a wrong report.

- the graphical user interface
- detectors from plugins, such as FindSecBugs or fb-contrib, and `-pluginList`
- system properties of SpotBugs, such as `-Dfindbugs.openworld=true`
- your own or remote stylesheets for `-html`
- another language or time zone than that of the system

Programs that call SpotBugs as a library, such as Eclipse, also get the Java code.

`-Dspotbugs.rs.verbose=true` makes the jar say which of both did the work, `-Dspotbugs.rs=false` always
uses Java.

## The other programs

The programs in SpotBugs' `bin` directory are included. The name of the executable selects one: a copy or
link named `fb`, `computeBugHistory`, `unionBugs` and so on behaves like that script. These were compared on
Windows only; on Linux and macOS the text of some errors can differ.

To replace a whole installation, put the executable into its `bin`, next to `lib`.

## JDKs

The JDK is part of the input: the classes under analysis refer to its classes, and its version decides how
some sets are ordered and numbers are printed. The port was compared with SpotBugs mostly on JDK 11, and
with fewer cases on 17 and 25.
