//! What differs between the versions of Java.

use std::sync::OnceLock;

/// The first one where a collection that is copied gets no larger table than it needs, and where a
/// number is printed with no more digits than it needs.
const EXACT: u32 = 19;

static FEATURE: OnceLock<u32> = OnceLock::new();

/// Notes the `java.version` that would run the original.
pub fn set_version(version: &str) {
    let end = version.find(|c: char| !c.is_ascii_digit()).unwrap_or(version.len());
    if let Ok(feature) = version[..end].parse() {
        // There is only one per run.
        let _ = FEATURE.set(feature);
    }
}

/// 0 for an unknown version, which counts as an old one.
pub fn feature() -> u32 {
    FEATURE.get().copied().unwrap_or_default()
}

pub fn prints_shortest_numbers() -> bool {
    feature() >= EXACT
}

/// The capacity that `HashMap` asks for when it knows how many entries come.
pub fn capacity_for(len: usize) -> usize {
    capacity_in(feature(), len)
}

fn capacity_in(feature: u32, len: usize) -> usize {
    if feature >= EXACT {
        (len as f64 / 0.75).ceil() as usize
    } else {
        (len as f32 / 0.75) as usize + 1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_tables_need_no_reserve_in_newer_versions() {
        assert_eq!([11, 25].map(|feature| capacity_in(feature, 12)), [17, 16]);
        assert_eq!([11, 25].map(|feature| capacity_in(feature, 13)), [18, 18]);
    }
}
