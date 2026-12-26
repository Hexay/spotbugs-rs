//! Port of `FindLocalSelfAssignment2`: `x = x` for a local variable.

use std::collections::HashSet;

use super::context::{ClassContext, ACC_STATIC};
use super::method_context::MethodContext;
use crate::bugs::{
    BugAnnotation, BugReporter, FieldAnnotation, LocalVariableAnnotation, HIGH_PRIORITY,
    NORMAL_PRIORITY,
};
use crate::classfile::instructions::{op, Instructions};
use crate::classfile::reader::Result;

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    for method in class.methods_with_code() {
        let mut loaded = None;
        let mut jump_target = None;
        let mut jumps = 0;
        let mut stored = HashSet::new();
        for instruction in Instructions::new(&method.code.bytecode) {
            let instruction = instruction?;
            if instruction.opcode == op::GOTO {
                jump_target = instruction.branch_target();
                jumps += 1;
                if jump_target < Some(instruction.pc as i64) {
                    loaded = None;
                }
                continue;
            }
            if instruction.is_load() && instruction.opcode != op::IINC {
                loaded = instruction.register();
                continue;
            }
            if instruction.is_store() && instruction.opcode != op::IINC {
                let Some(register) = instruction.register() else { continue };
                let is_first = stored.insert(register);
                let is_jump_target = jump_target == Some(instruction.pc as i64);
                if loaded == Some(register)
                    && jumps < 2
                    && !is_jump_target
                    && report(&method, register, instruction.pc, is_first, bugs)
                {
                    // The original forgets to forget the load here.
                    continue;
                }
            }
            loaded = None;
            jumps = 0;
        }
    }
    Ok(())
}

/// Returns whether a field was probably meant.
fn report(
    method: &MethodContext,
    register: u16,
    pc: usize,
    is_first_store: bool,
    bugs: &mut BugReporter,
) -> bool {
    let name = &method.method.name;
    let is_setter = name.starts_with("set") && method.code.bytecode.len() <= 5;
    let is_obvious = name == "<init>" || is_setter || is_first_store;
    let priority = if is_obvious { HIGH_PRIORITY } else { NORMAL_PRIORITY };
    let local = method.local_variable(register.into(), pc as i32, pc as i32);
    let is_named = local.role == LocalVariableAnnotation::NAMED_ROLE;

    let in_static = method.method.access & ACC_STATIC != 0;
    let mut fields = method.class.class.fields.iter();
    let field = fields.find(|field| {
        is_named && field.name == local.name && (field.access & ACC_STATIC != 0 || !in_static)
    });
    let (kind, priority) = match field {
        Some(_) => ("SA_LOCAL_SELF_ASSIGNMENT_INSTEAD_OF_FIELD", priority),
        None => ("SA_LOCAL_SELF_ASSIGNMENT", priority + i32::from(!is_named)),
    };
    let mut bug = method.bug(kind, priority);
    bug.annotations.push(BugAnnotation::LocalVariable(local));
    bug.annotations.extend(field.map(|field| {
        let role = FieldAnnotation::DID_YOU_MEAN_ROLE;
        BugAnnotation::Field(FieldAnnotation { role, ..method.class.field_annotation(field) })
    }));
    bug.annotations.push(BugAnnotation::SourceLine(method.source_line_at(pc)));
    bugs.report(bug);
    field.is_some()
}
