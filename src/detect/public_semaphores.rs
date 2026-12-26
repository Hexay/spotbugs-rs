//! Port of `PublicSemaphores`: `wait` or `notify` on `this` in a public class.

use super::context::{ClassContext, ACC_PUBLIC, ACC_STATIC};
use crate::bugs::{BugReporter, NORMAL_PRIORITY};
use crate::classfile::instructions::{op, Instructions};
use crate::classfile::reader::Result;

/// Reports only the first occurrence in a class.
pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    if class.class.access & ACC_PUBLIC == 0 || class.class_name.contains('$') {
        return Ok(());
    }
    for method in class.methods_with_code().filter(|m| m.method.access & ACC_STATIC == 0) {
        let mut this_loaded = false;
        for instruction in Instructions::new(&method.code.bytecode) {
            let instruction = instruction?;
            if !this_loaded {
                this_loaded = instruction.opcode == op::ALOAD_0;
                continue;
            }
            this_loaded = false;
            if instruction.opcode != op::INVOKEVIRTUAL {
                continue;
            }
            let called = class.class.constants.member(instruction.index())?;
            if called.class == "java/lang/Object"
                && matches!(called.name, "wait" | "notify" | "notifyAll")
            {
                bugs.report(method.bug_at("PS_PUBLIC_SEMAPHORES", NORMAL_PRIORITY, instruction.pc));
                return Ok(());
            }
        }
    }
    Ok(())
}
