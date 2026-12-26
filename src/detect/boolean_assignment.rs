//! Port of `QuestionableBooleanAssignment`: `if (flag = true)`.

use super::context::ClassContext;
use crate::bugs::{BugReporter, HIGH_PRIORITY};
use crate::classfile::instructions::{op, Instructions};
use crate::classfile::reader::Result;

#[derive(Clone, Copy)]
enum Stage {
    Start,
    ConstantLoaded,
    Duplicated,
    Stored,
    /// With the position of the jump.
    Tested(usize),
    /// After a jump over a single instruction, as in a conditional expression.
    Skipping,
}

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    for method in class.methods_with_code() {
        let mut stage = Stage::Start;
        for instruction in Instructions::new(&method.code.bytecode) {
            let instruction = instruction?;
            let opcode = instruction.opcode;
            let target = instruction.branch_target();
            stage = match (stage, opcode) {
                (_, op::GOTO) if target == Some(instruction.pc as i64 + 4) => Stage::Skipping,
                (Stage::Start, op::ICONST_0 | op::ICONST_1) => Stage::ConstantLoaded,
                (Stage::ConstantLoaded, op::DUP) => Stage::Duplicated,
                (Stage::Duplicated, op::ISTORE | op::ISTORE_0..=op::ISTORE_3) => Stage::Stored,
                (Stage::Stored, op::IFEQ | op::IFNE) => Stage::Tested(instruction.pc),
                (Stage::Tested(pc), _) => {
                    let constants = &class.class.constants;
                    let is_assertion = opcode == op::NEW
                        && constants.class_name(instruction.index())? == "java/lang/AssertionError";
                    if !is_assertion {
                        let kind = "QBA_QUESTIONABLE_BOOLEAN_ASSIGNMENT";
                        bugs.report(method.bug_at(kind, HIGH_PRIORITY, pc));
                    }
                    Stage::Start
                }
                _ => Stage::Start,
            };
        }
    }
    Ok(())
}
