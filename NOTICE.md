# Notices

spotbugs-rs is an independent port of [SpotBugs](https://github.com/spotbugs/spotbugs) 4.10.5. It is not
affiliated with or endorsed by the SpotBugs project.

- **SpotBugs**, which succeeds FindBugs, is copyright of the University of Maryland and the SpotBugs
  contributors, under the LGPL 2.1 or later. The Rust code is derived from its Java source, and most of
  `resources/` is copied from it. spotbugs-rs is under the same license, see `LICENSE`.
- **`spotbugs.jar` in the releases** is the original `spotbugs.jar` 4.10.5 with two main methods changed by
  `java/BuildJar.java`, and with `NativePort.class` and the executables added. The source of the original is at
  <https://github.com/spotbugs/spotbugs/tree/4.10.5>.
- **JSR-305 annotations** (`resources/jsr305-3.0.2.jar`, also inside the executable) are under the New BSD
  license, <https://opensource.org/license/bsd-3-clause>.
- **CWE** (`resources/CWE_4.10.json`) is copyright of The MITRE Corporation, used under its
  [terms of use](https://cwe.mitre.org/about/termsofuse.html).
