//! Port of `PreferZeroLengthArrays`: returning null instead of an empty array.

use super::context::ClassContext;
use crate::bugs::{BugAnnotation, BugReporter, LOW_PRIORITY};
use crate::classfile::instructions::{op, Instructions};
use crate::classfile::reader::Result;
use crate::stack::return_type;

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    for method in class.methods_with_code() {
        if method.method.name == "listFiles"
            || !return_type(&method.method.descriptor).starts_with('[')
        {
            continue;
        }
        let mut lines = Vec::new();
        let mut previous = op::NOP;
        for instruction in Instructions::new(&method.code.bytecode) {
            let instruction = instruction?;
            if instruction.opcode == op::ARETURN && previous == op::ACONST_NULL {
                lines.push(BugAnnotation::SourceLine(method.source_line_at(instruction.pc)));
            }
            previous = instruction.opcode;
        }
        if !lines.is_empty() {
            let mut bug = method.bug("PZLA_PREFER_ZERO_LENGTH_ARRAYS", LOW_PRIORITY);
            bug.annotations.extend(lines);
            bugs.report(bug);
        }
    }
    Ok(())
}
