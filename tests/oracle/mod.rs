//! Runs a program of `tests/oracle_java` with the JDK on PATH.

use std::io::Write;
use std::process::{Command, Stdio};

pub fn run_java(program: &str, input: &str) -> String {
    let source = format!("{}/tests/oracle_java/{program}.java", env!("CARGO_MANIFEST_DIR"));
    let mut child = Command::new("java")
        .args(["-Xmx128m", &source])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let input = input.to_owned();
    // The program may write before it has read everything.
    let writer = std::thread::spawn(move || stdin.write_all(input.as_bytes()));
    let output = child.wait_with_output().unwrap();
    writer.join().unwrap().unwrap();
    assert!(output.status.success());
    String::from_utf8(output.stdout).unwrap().replace("\r\n", "\n")
}
