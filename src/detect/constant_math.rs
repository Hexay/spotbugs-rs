//! Port of `UnnecessaryMath`: calls to `Math` whose result is a constant.

use super::context::ClassContext;
use crate::bugs::{BugReporter, LOW_PRIORITY};
use crate::classfile::instructions::{op, Instruction, Instructions};
use crate::classfile::reader::Result;
use crate::classfile::{Constant, ConstantPool};

const MATH: &str = "java/lang/Math";

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    let constants = &class.class.constants;
    if !constants.mentions_class(MATH) {
        return Ok(());
    }
    for method in class.methods_with_code().filter(|m| m.method.name != "<clinit>") {
        let mut argument: Option<f64> = None;
        for instruction in Instructions::new(&method.code.bytecode) {
            let instruction = instruction?;
            // Of two constants in a row the original only notices the first.
            let Some(value) = argument.take() else {
                argument = loaded_constant(constants, &instruction)?;
                continue;
            };
            if instruction.opcode != op::INVOKESTATIC {
                continue;
            }
            let called = constants.member(instruction.index())?;
            if called.class == MATH && is_unnecessary(called.name, value) {
                bugs.report(method.bug_at("UM_UNNECESSARY_MATH", LOW_PRIORITY, instruction.pc));
            }
        }
    }
    Ok(())
}

/// The original misses floats that a plain `ldc` loads.
fn loaded_constant(constants: &ConstantPool, instruction: &Instruction) -> Result<Option<f64>> {
    Ok(match instruction.opcode {
        op::DCONST_0 => Some(0.0),
        op::DCONST_1 => Some(1.0),
        op::LDC_W | op::LDC2_W => match constants.get(instruction.index())? {
            Constant::Double(value) => Some(*value),
            Constant::Float(value) => Some((*value).into()),
            Constant::Long(value) => Some(*value as f64),
            _ => None,
        },
        _ => None,
    })
}

fn is_unnecessary(method: &str, value: f64) -> bool {
    match method {
        "abs" | "ceil" | "floor" | "rint" | "round" => true,
        "acos" | "asin" | "atan" | "cbrt" | "exp" | "log" | "log10" | "pow" | "sqrt"
        | "toDegrees" => value == 0.0 || value == 1.0,
        "atan2" | "cos" | "cosh" | "expm1" | "sin" | "sinh" | "tan" | "tanh" | "toRadians" => {
            value == 0.0
        }
        _ => false,
    }
}
