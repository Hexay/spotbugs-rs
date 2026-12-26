//! Compares the referenced-class list, order included, with SpotBugs 4.10.5 on Corretto 11.0.31.
//! Fixtures come from `java -Dfindbugs.progress=true -jar spotbugs.jar ...`.

use std::path::{Path, PathBuf};

use spotbugs::analysis::Program;
use spotbugs::classpath::Input;
use spotbugs::report::{ErrorLog, LoadLog, Progress};

fn check(name: &str) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let oracle = std::env::var_os("ORACLE_DIR").map_or(root.join("oracle"), PathBuf::from);
    let jar = oracle.join(format!("spotbugs-4.10.5/lib/{name}.jar"));
    let fixture = root.join(format!("tests/fixtures/referenced/{name}.txt"));
    let java_home = std::env::var("JAVA_HOME").expect("JAVA_HOME");

    let input = Input {
        files: &[jar.display().to_string()],
        aux_entries: &[],
        java_home: Path::new(&java_home),
        scan_nested: false,
    };
    let mut errors = ErrorLog::default();
    let mut log = LoadLog { errors: &mut errors, progress: &mut Progress::new(false) };
    let actual = Program::load(&input, &mut log).unwrap().referenced;
    let fixture = std::fs::read_to_string(fixture).unwrap();
    let expected: Vec<&str> = fixture.lines().collect();

    let extra: Vec<_> = actual.iter().filter(|a| !expected.contains(&a.as_str())).collect();
    let absent: Vec<_> = expected.iter().filter(|e| !actual.iter().any(|a| a == *e)).collect();
    assert!(extra.is_empty() && absent.is_empty(), "extra: {extra:?}\nabsent: {absent:?}");
    assert_eq!(actual, expected, "same classes, different order");
}

#[test]
fn jcip() {
    check("jcip-annotations-1.0-1");
}

#[test]
fn asm() {
    check("asm-9.11");
}

#[test]
fn gson() {
    check("gson-2.14.0");
}
