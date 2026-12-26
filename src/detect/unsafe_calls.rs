//! Port of `UnsafeDetector`: calls to `Unsafe`.

use super::context::ClassContext;
use crate::bugs::{BugAnnotation, BugReporter, HIGH_PRIORITY};
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    for method in class.methods_with_code() {
        let mut scan = method.stack_scan();
        while let Some(at) = scan.next()? {
            if at.opcode() != op::INVOKEVIRTUAL {
                continue;
            }
            let called = class.class.constants.member(at.instruction.index())?;
            if matches!(called.class, "sun/misc/Unsafe" | "jdk/internal/misc/Unsafe") {
                let mut bug = method.bug_at("UNS_UNSAFE_CALL", HIGH_PRIORITY, at.instruction.pc);
                bug.annotations.push(method.called_method(&at, &scan.stack)?);
                bug.annotations.push(BugAnnotation::Class(class.foreign_class(called.class)));
                bugs.report(bug);
            }
        }
    }
    Ok(())
}
