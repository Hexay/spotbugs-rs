//! Port of `FindEmptySynchronizedBlock`.

use super::context::ClassContext;
use crate::bugs::{BugReporter, NORMAL_PRIORITY};
use crate::classfile::instructions::{op, Instructions};
use crate::classfile::reader::Result;

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    for method in class.methods_with_code() {
        let mut previous = [op::NOP; 2];
        for instruction in Instructions::new(&method.code.bytecode) {
            let instruction = instruction?;
            if instruction.opcode == op::MONITOREXIT && previous.contains(&op::MONITORENTER) {
                bugs.report(method.bug_at("ESync_EMPTY_SYNC", NORMAL_PRIORITY, instruction.pc));
            }
            previous = [previous[1], instruction.opcode];
        }
    }
    Ok(())
}
