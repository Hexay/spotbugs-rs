//! Port of `FindFloatMath`.

use super::context::ClassContext;
use crate::bugs::{BugReporter, LOW_PRIORITY, NORMAL_PRIORITY};
use crate::classfile::instructions::{op, Instructions};
use crate::classfile::reader::Result;

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    for method in class.methods_with_code() {
        let name = method.fully_qualified_name();
        if ["float", "Float", "FLOAT"].iter().any(|word| name.contains(word)) {
            continue;
        }
        for instruction in Instructions::new(&method.code.bytecode) {
            let instruction = instruction?;
            let priority = match instruction.opcode {
                op::FMUL | op::FDIV => LOW_PRIORITY,
                op::FADD | op::FSUB | op::FREM => NORMAL_PRIORITY,
                _ => continue,
            };
            bugs.report(method.bug_at("FL_MATH_USING_FLOAT_PRECISION", priority, instruction.pc));
        }
    }
    Ok(())
}
