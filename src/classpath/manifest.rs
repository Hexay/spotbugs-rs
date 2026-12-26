//! `ClassPathBuilder.scanJarManifestForClassPathEntries`

/// The names in `Class-Path`, relative to the archive.
pub fn class_path_entries(manifest: &[u8]) -> Vec<String> {
    let class_path = main_attribute(&String::from_utf8_lossy(manifest), "Class-Path");
    let Some(class_path) = class_path else { return Vec::new() };
    let mut entries: Vec<String> = class_path.split_whitespace().map(str::to_owned).collect();
    // `String.split` returns an empty name here, which stands for the directory of the archive.
    if class_path.is_empty() || (!entries.is_empty() && class_path.starts_with(char::is_whitespace)) {
        entries.insert(0, String::new());
    }
    entries
}

/// Reads a main-section attribute, joining continuation lines.
fn main_attribute(manifest: &str, wanted: &str) -> Option<String> {
    let mut value: Option<String> = None;
    for line in manifest.lines().take_while(|line| !line.is_empty()) {
        match (line.strip_prefix(' '), &mut value) {
            (Some(rest), Some(value)) => value.push_str(rest),
            (Some(_), None) => {}
            (None, Some(_)) => break,
            (None, None) => {
                let attribute = line.split_once(": ");
                value = attribute
                    .filter(|(name, _)| name.eq_ignore_ascii_case(wanted))
                    .map(|(_, v)| v.to_owned());
            }
        }
    }
    value
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joins_continuation_lines_in_main_section_only() {
        let manifest = "Main-Class: A\r\nClass-Path: a.jar b.\r\n jar\r\nX: y\r\n\r\nFoo: z\r\n";
        assert_eq!(main_attribute(manifest, "class-path").as_deref(), Some("a.jar b.jar"));
        assert_eq!(main_attribute(manifest, "Foo"), None);
        assert_eq!(class_path_entries(manifest.as_bytes()), ["a.jar", "b.jar"]);
    }

    #[test]
    fn keeps_the_empty_name_of_a_leading_blank() {
        assert_eq!(class_path_entries(b"Class-Path:  a.jar\n"), ["", "a.jar"]);
        assert_eq!(class_path_entries(b"Class-Path: \n"), [""]);
    }
}
