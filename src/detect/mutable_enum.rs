//! Port of `MutableEnum`: public enums with fields that can change.

use super::context::{is_synthetic, ClassContext, ACC_FINAL, ACC_PUBLIC, ACC_STATIC};
use super::method_context::MethodContext;
use crate::bugs::{BugAnnotation, BugInstance, BugReporter, NORMAL_PRIORITY};
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::stack::argument_count;

const ACC_ENUM: u16 = 0x4000;

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    if class.class.access & (ACC_ENUM | ACC_PUBLIC) != ACC_ENUM | ACC_PUBLIC {
        return Ok(());
    }
    let mut has_hidden_field = false;
    for field in &class.class.fields {
        if field.access & (ACC_STATIC | ACC_FINAL) != 0 || is_synthetic(field) {
            continue;
        }
        if field.access & ACC_PUBLIC == 0 {
            has_hidden_field = true;
            continue;
        }
        let mut bug = BugInstance::new("ME_MUTABLE_ENUM_FIELD", NORMAL_PRIORITY);
        bug.annotations.push(BugAnnotation::Class(class.annotation()));
        bug.annotations.push(BugAnnotation::Field(class.field_annotation(field)));
        bugs.report(bug);
    }
    if has_hidden_field {
        for method in class.methods_with_code() {
            let is_public = method.method.access & ACC_PUBLIC != 0;
            if is_public && argument_count(&method.method.descriptor) > 0 {
                find_setters(&method, bugs)?;
            }
        }
    }
    Ok(())
}

/// Only looks at the instructions before the first jump, which a switch does not count as.
fn find_setters(method: &MethodContext, bugs: &mut BugReporter) -> Result<()> {
    let mut has_branched = false;
    let mut scan = method.stack_scan();
    while let Some(at) = scan.next()? {
        has_branched |= at.instruction.is_jump()
            || matches!(at.opcode(), op::IRETURN..=op::RETURN | op::ATHROW);
        if has_branched || at.opcode() != op::PUTFIELD {
            continue;
        }
        let Ok(Some(field)) = at.found_field() else { continue };
        if field.id.class == method.class.class.name
            && scan.stack.item(0).borrow().is_initial_parameter
        {
            let mut bug = method.bug("ME_ENUM_FIELD_SETTER", NORMAL_PRIORITY);
            bug.annotations.push(method.class.known_field(&field.id));
            let line = method.source_line_at(at.instruction.pc);
            bug.annotations.push(BugAnnotation::SourceLine(line));
            bugs.report(bug);
        }
    }
    Ok(())
}
