//! Compares compressed reports with the real JDK. Needs `java` 11+ on PATH.

mod oracle;

use std::io::Write;

use oracle::run_java;
use spotbugs::java::gzip_output;

fn compressed(text: &str) -> String {
    let mut out = gzip_output(Vec::new());
    out.write_all(text.as_bytes()).unwrap();
    out.finish().unwrap().iter().map(|byte| format!("{byte:02x}")).collect()
}

#[test]
fn compresses_to_the_bytes_of_the_jdk() {
    let messages = include_str!("../resources/messages.xml");
    let characters = include_str!("../resources/characters.txt");
    let words: String = (0..200_000u64)
        .map(|n| format!("{:x}", (n * n).wrapping_mul(2_654_435_761)))
        .collect();
    for text in ["", "a", &"ab".repeat(100_000), messages, characters, &words] {
        let jdk = run_java("Gzip", text);
        let ours = compressed(text);
        assert!(jdk.lines().all(|line| line == ours), "{} bytes compress differently", text.len());
    }
}
