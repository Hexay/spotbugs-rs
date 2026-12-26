//! Port of `IDivResultCastToDouble`: integers converted to floating point too late or in vain.

use super::context::ClassContext;
use crate::bugs::{BugAccumulator, BugReporter, HIGH_PRIORITY, NORMAL_PRIORITY};
use crate::classfile::instructions::{op, Instructions};
use crate::classfile::reader::Result;

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    for method in class.methods_with_code() {
        let mut found = BugAccumulator::default();
        let mut previous = op::NOP;
        let mut cast_quotient = None;
        for instruction in Instructions::new(&method.code.bytecode) {
            let instruction = instruction?;
            let mut math_method = "";
            if instruction.opcode == op::INVOKESTATIC {
                let called = class.class.constants.member(instruction.index())?;
                if matches!(called.class, "java/lang/Math" | "java/lang/StrictMath") {
                    math_method = called.name;
                }
            }
            let pending = cast_quotient.take();
            match (previous, math_method) {
                (op::I2D | op::L2D, "ceil") => {
                    let bug = method.bug("ICAST_INT_CAST_TO_DOUBLE_PASSED_TO_CEIL", HIGH_PRIORITY);
                    found.add(bug, method.accumulated_line_at(instruction.pc), bugs);
                }
                (op::I2F | op::L2F, "round") => {
                    let bug = method.bug("ICAST_INT_CAST_TO_FLOAT_PASSED_TO_ROUND", NORMAL_PRIORITY);
                    found.add(bug, method.accumulated_line_at(instruction.pc), bugs);
                }
                _ => {
                    if let Some(line) = pending {
                        let bug = method.bug("ICAST_IDIV_CAST_TO_DOUBLE", NORMAL_PRIORITY);
                        found.add(bug, line, bugs);
                    }
                }
            }
            if matches!(
                (previous, instruction.opcode),
                (op::IDIV, op::I2D | op::I2F) | (op::LDIV, op::L2D | op::L2F)
            ) {
                cast_quotient = Some(method.source_line_at(instruction.pc));
            }
            previous = instruction.opcode;
        }
        found.report(bugs);
    }
    Ok(())
}
