//! Port of `workflow/FileBugHash` and the `FileStats` elements made from it.

use std::collections::BTreeMap;

use super::XmlOutput;
use crate::bugs::{md5_hex, BugCollection};
use crate::java::utf8_encoder_buffer;

#[derive(Default)]
struct FileStats {
    bug_count: usize,
    size: usize,
    /// Text that the original hashes; empty without bugs.
    bug_keys: String,
}

/// The classes are given by name, source file and size.
pub fn write_file_stats<'a>(
    xml: &mut XmlOutput,
    classes: impl Iterator<Item = (&'a str, &'a str, usize)>,
    bugs: &BugCollection,
) {
    let mut files: BTreeMap<String, FileStats> = BTreeMap::new();
    for (name, source_file, size) in classes {
        let path = match name.rsplit_once('.') {
            Some((package, _)) => format!("{}/{source_file}", package.replace('.', "/")),
            None => source_file.to_owned(),
        };
        files.entry(path).or_default().size += size;
    }
    for bug in bugs.iter() {
        let source = bug.primary_source_line();
        let file = files.entry(source.source_path()).or_default();
        file.bug_count += 1;
        let (line, pc) = (source.lines.0, source.bytecode.0);
        file.bug_keys.push_str(&format!("{}-{line}.{pc} ", bug.instance_key()));
    }
    for (path, file) in files {
        xml.start_tag("FileStats");
        xml.attribute("path", path);
        xml.attribute("bugCount", file.bug_count);
        xml.attribute("size", file.size);
        if !file.bug_keys.is_empty() {
            // The original hashes the padding of its encoder buffer too.
            xml.attribute("bugHash", md5_hex(&utf8_encoder_buffer(&file.bug_keys)));
        }
        xml.stop_empty_tag();
    }
}
