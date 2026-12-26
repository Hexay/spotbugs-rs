//! Port of `AppendingToAnObjectOutputStream`.

use super::context::ClassContext;
use crate::bugs::{BugReporter, HIGH_PRIORITY};
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::stack::SpecialKind;

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    if !class.class.constants.mentions_class("java/io/ObjectOutputStream") {
        return Ok(());
    }
    for method in class.methods_with_code() {
        let mut scan = method.stack_scan();
        while let Some(at) = scan.next()? {
            if at.opcode() != op::INVOKESPECIAL {
                continue;
            }
            let called = class.class.constants.member(at.instruction.index())?;
            // The original also tracks opened files itself, but in a flag that is never set.
            if called.class == "java/io/ObjectOutputStream"
                && called.name == "<init>"
                && called.descriptor == "(Ljava/io/OutputStream;)V"
                && scan.stack.item(0).borrow().special_kind == SpecialKind::FileOpenedInAppendMode
            {
                let pc = at.instruction.pc;
                bugs.report(method.bug_at("IO_APPENDING_TO_OBJECT_OUTPUT_STREAM", HIGH_PRIORITY, pc));
            }
        }
    }
    Ok(())
}
