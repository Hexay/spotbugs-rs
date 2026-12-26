//! Port of `FindSpinLoop`: a loop that does nothing but read a field.

use super::context::ClassContext;
use super::null_comparison::compares_null;
use crate::bugs::{BugAnnotation, BugReporter, NORMAL_PRIORITY};
use crate::classfile::instructions::{op, Instructions};
use crate::classfile::reader::Result;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    Nothing,
    Reference,
    Field,
}

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    for method in class.methods_with_code() {
        let mut stage = Stage::Nothing;
        let mut start = 0;
        let mut last_field = None;
        let mut previous = [op::NOP; 4];
        for instruction in Instructions::new(&method.code.bytecode) {
            let instruction = instruction?;
            let opcode = instruction.opcode;
            let begins = matches!(
                opcode,
                op::ACONST_NULL | op::ALOAD | op::ALOAD_0..=op::ALOAD_3 | op::GETSTATIC
            );
            if begins && stage == Stage::Nothing {
                start = instruction.pc;
            }
            match opcode {
                op::GETSTATIC | op::GETFIELD => {
                    let field = class.class.constants.member(instruction.index())?;
                    class.check_source_file(field.class);
                    last_field = Some((field, opcode == op::GETSTATIC));
                    let continues = opcode == op::GETSTATIC || stage != Stage::Nothing;
                    stage = if continues { Stage::Field } else { Stage::Nothing };
                }
                _ if begins => stage = Stage::Reference,
                op::GOTO | op::IFNE | op::IFEQ | op::IFNULL | op::IFNONNULL
                | op::IF_ACMPEQ | op::IF_ACMPNE
                    if !matches!(opcode, op::IF_ACMPEQ | op::IF_ACMPNE)
                        || compares_null(&previous) =>
                {
                    let target = instruction.branch_target().unwrap_or(i64::MAX);
                    match last_field.filter(|_| stage == Stage::Field && target == start as i64) {
                        Some((field, is_static)) => {
                            let mut bug = method.bug("SP_SPIN_ON_FIELD", NORMAL_PRIORITY);
                            let field = class.referenced_field(field, is_static);
                            bug.annotations.push(BugAnnotation::Field(field));
                            let line = method.source_line_at(start);
                            bug.annotations.push(BugAnnotation::SourceLine(line));
                            bugs.report(bug);
                            stage = Stage::Nothing;
                        }
                        None if target < instruction.pc as i64 => stage = Stage::Nothing,
                        None => {}
                    }
                }
                _ => stage = Stage::Nothing,
            }
            previous.rotate_right(1);
            previous[0] = if instruction.is_wide { op::WIDE } else { opcode };
        }
    }
    Ok(())
}

