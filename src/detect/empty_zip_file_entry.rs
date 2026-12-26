//! Port of `EmptyZipFileEntry`: `putNextEntry` followed at once by `closeEntry`.

use super::context::ClassContext;
use crate::bugs::{BugReporter, NORMAL_PRIORITY};
use crate::classfile::instructions::{op, Instructions};
use crate::classfile::reader::Result;

/// Largest distance in bytes between the two calls.
const MAX_DISTANCE: usize = 7;

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    for method in class.methods_with_code() {
        // Where an entry was last put, and the bug if it is closed right away.
        let mut opened: Option<(usize, &str, &str)> = None;
        for instruction in Instructions::new(&method.code.bytecode) {
            let instruction = instruction?;
            if instruction.opcode != op::INVOKEVIRTUAL {
                continue;
            }
            let called = class.class.constants.member(instruction.index())?;
            match (called.name, opened) {
                ("putNextEntry", _) => {
                    let kind = match called.class {
                        "java/util/zip/ZipOutputStream" => Some("AM_CREATES_EMPTY_ZIP_FILE_ENTRY"),
                        "java/util/jar/JarOutputStream" => Some("AM_CREATES_EMPTY_JAR_FILE_ENTRY"),
                        _ => None,
                    };
                    opened = kind.map(|kind| (instruction.pc, called.class, kind));
                }
                ("closeEntry", Some((pc, stream, kind)))
                    if instruction.pc - pc <= MAX_DISTANCE && called.class == stream =>
                {
                    bugs.report(method.bug_at(kind, NORMAL_PRIORITY, instruction.pc));
                }
                _ => {}
            }
        }
    }
    Ok(())
}
