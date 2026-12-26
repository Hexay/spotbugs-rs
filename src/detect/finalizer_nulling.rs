//! Port of `FinalizerNullsFields`.

use super::context::ClassContext;
use crate::bugs::{BugAccumulator, BugAnnotation, BugReporter, HIGH_PRIORITY, NORMAL_PRIORITY};
use crate::classfile::instructions::{op, Instructions};
use crate::classfile::reader::Result;

/// Progress through `this.field = null`.
#[derive(Clone, Copy)]
enum Stage {
    Start,
    ThisLoaded,
    NullLoaded,
}

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    for method in class.methods_with_code() {
        if method.method.name != "finalize" || method.method.descriptor != "()V" {
            continue;
        }
        let mut found = BugAccumulator::default();
        let mut nulls_field = false;
        let mut does_more = false;
        let mut stage = Stage::Start;
        for instruction in Instructions::new(&method.code.bytecode) {
            let instruction = instruction?;
            stage = match (stage, instruction.opcode) {
                (Stage::Start, op::ALOAD_0) => Stage::ThisLoaded,
                (Stage::ThisLoaded, op::ACONST_NULL) => Stage::NullLoaded,
                (Stage::NullLoaded, op::PUTFIELD) => {
                    let field = class.class.constants.member(instruction.index())?;
                    let mut bug = method.bug("FI_FINALIZER_NULLS_FIELDS", NORMAL_PRIORITY);
                    let field = BugAnnotation::Field(class.referenced_field(field, false));
                    bug.annotations.push(field);
                    found.add(bug, method.accumulated_line_at(instruction.pc), bugs);
                    nulls_field = true;
                    Stage::Start
                }
                (_, op::RETURN) => Stage::Start,
                _ => {
                    does_more = true;
                    Stage::Start
                }
            };
        }
        found.report(bugs);
        if nulls_field && !does_more {
            bugs.report(method.bug("FI_FINALIZER_ONLY_NULLS_FIELDS", HIGH_PRIORITY));
        }
    }
    Ok(())
}
