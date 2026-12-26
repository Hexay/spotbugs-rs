//! Compares the JDK emulation in `spotbugs::java` with the real JDK. Needs `java` 11+ on PATH.

mod oracle;

use oracle::run_java;
use spotbugs::java::{double_to_string, float_to_string, utf8_encoder_buffer};

#[test]
fn encoder_buffer_length_matches_jdk() {
    let mut lines = Vec::new();
    for unit in ["a", "é", "漢", "😀", "aé", "aaaaaaaaaaaaaaaaaaaa漢"] {
        lines.extend((1..300).map(|n| unit.repeat(n)));
    }
    let ours: Vec<usize> = lines.iter().map(|l| utf8_encoder_buffer(l).len()).collect();
    let jdk = run_java("EncoderBuffer", &(lines.join("\n") + "\n"));
    let jdk: Vec<usize> = jdk.lines().map(|n| n.parse().unwrap()).collect();
    assert_eq!(ours, jdk);
}

/// Holds for JDKs before 19.
#[test]
fn number_text_matches_jdk() {
    let mut doubles: Vec<f64> = vec![f64::MIN_POSITIVE, f64::MAX, 5e-324, 2e-3, 2e23, 0.1, -0.0];
    doubles.extend((-1074..1024).map(|exponent| 2f64.powi(exponent)));
    doubles.extend((0..64).flat_map(|n| [(1u64 << n) as f64 - 1.0, (1u64 << n) as f64 + 1.0]));
    doubles.extend((-400..400).flat_map(|n| [f64::from(n) / 100.0, f64::from(n) * 1e5]));
    let mut floats: Vec<f32> = doubles.iter().map(|value| *value as f32).collect();
    floats.extend((0..23).map(|n| f32::from_bits(1 << n)));
    let mut state = 0x9E37_79B9_7F4A_7C15u64;
    for _ in 0..200_000 {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        doubles.push(f64::from_bits(state));
        floats.push(f32::from_bits(state as u32));
    }
    let bits = doubles.iter().map(|value| format!("d{:x}\n", value.to_bits()));
    let input: String = bits.chain(floats.iter().map(|v| format!("f{:x}\n", v.to_bits()))).collect();
    let ours = doubles.iter().map(|value| double_to_string(*value));
    let ours = ours.chain(floats.iter().map(|value| float_to_string(*value)));

    let jdk = run_java("NumberText", &input);
    let differing: Vec<_> =
        ours.zip(jdk.lines()).zip(input.lines()).filter(|((ours, jdk), _)| ours != jdk).collect();
    assert_eq!(jdk.lines().count(), doubles.len() + floats.len());
    assert!(differing.is_empty(), "{} differ: {:?}", differing.len(), &differing[..differing.len().min(12)]);
}
