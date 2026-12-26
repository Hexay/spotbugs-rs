//! Port of `FindUnconditionalWait`: the first `wait` after a `monitorenter` without a branch.

use super::context::ClassContext;
use crate::bugs::{BugReporter, LOW_PRIORITY, NORMAL_PRIORITY};
use crate::classfile::instructions::{op, Instructions};
use crate::classfile::reader::Result;

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    for method in class.methods_with_code() {
        let mut in_block = false;
        for instruction in Instructions::new(&method.code.bytecode) {
            let instruction = instruction?;
            if !in_block {
                in_block = instruction.opcode == op::MONITORENTER;
            } else if instruction.is_branch() {
                in_block = false;
            } else if instruction.opcode == op::INVOKEVIRTUAL {
                let called = class.class.constants.member(instruction.index())?;
                if called.name == "wait" {
                    let without_timeout = called.descriptor == "()V";
                    let priority = if without_timeout { NORMAL_PRIORITY } else { LOW_PRIORITY };
                    bugs.report(method.bug_at("UW_UNCOND_WAIT", priority, instruction.pc));
                    break;
                }
            }
        }
    }
    Ok(())
}
