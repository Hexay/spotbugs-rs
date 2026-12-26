//! Port of `MutableLock`: synchronizing on a field that the method has just assigned.

use std::collections::HashSet;

use super::context::{ClassContext, ACC_FINAL};
use crate::bugs::{BugAnnotation, BugReporter, NORMAL_PRIORITY};
use crate::classfile::instructions::{op, Instructions};
use crate::classfile::reader::Result;

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    let is_final =
        |name: &str| class.class.fields.iter().any(|f| f.name == name && f.access & ACC_FINAL != 0);
    for method in class.methods_with_code() {
        let mut assigned = HashSet::new();
        let mut this_on_top = false;
        for instruction in Instructions::new(&method.code.bytecode) {
            let instruction = instruction?;
            let had_this = std::mem::replace(&mut this_on_top, instruction.opcode == op::ALOAD_0);
            if instruction.opcode == op::MONITOREXIT {
                assigned.clear();
            }
            if !matches!(instruction.opcode, op::PUTFIELD | op::GETFIELD) {
                continue;
            }
            let field = class.class.constants.member(instruction.index())?;
            if field.class != class.class.name {
                continue;
            }
            if instruction.opcode == op::PUTFIELD {
                assigned.insert(field.name);
                continue;
            }
            // getfield, dup, astore_n, monitorenter
            let opcode_after = |bytes| method.code.bytecode.get(instruction.pc + bytes).copied();
            if had_this
                && assigned.contains(field.name)
                && opcode_after(3) == Some(op::DUP)
                && opcode_after(5) == Some(op::MONITORENTER)
                && !is_final(field.name)
            {
                let mut bug = method.bug("ML_SYNC_ON_UPDATED_FIELD", NORMAL_PRIORITY);
                let field = class.referenced_field(field, false);
                bug.annotations.push(BugAnnotation::Field(field));
                let line = method.source_line_at(instruction.pc + 5);
                bug.annotations.push(BugAnnotation::SourceLine(line));
                bugs.report(bug);
            }
        }
    }
    Ok(())
}
