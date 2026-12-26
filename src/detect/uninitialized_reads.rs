//! Port of `FindUninitializedGet`: constructors that read a field before it has a value.

use std::collections::HashSet;

use super::context::{ClassContext, ACC_STATIC};
use super::method_context::MethodContext;
use crate::analysis::MemberId;
use crate::bugs::{
    BugAnnotation, BugInstance, BugReporter, LocalVariableAnnotation, HIGH_PRIORITY, LOW_PRIORITY,
    NORMAL_PRIORITY,
};
use crate::classfile::instructions::{op, Instruction};
use crate::classfile::reader::Result;
use crate::classfile::MemberRef;

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    for method in class.methods_with_code() {
        let is_checked = method.method.name == "<init>"
            && !method.method.descriptor.contains(&class.class.name);
        if is_checked {
            for (_, bug) in find_reads(&method)? {
                bugs.report(bug);
            }
        }
    }
    Ok(())
}

/// With the position of each read.
fn find_reads(method: &MethodContext) -> Result<Vec<(i64, BugInstance)>> {
    let mut found: Vec<(i64, BugInstance)> = Vec::new();
    let mut initialized: HashSet<MemberId> = HashSet::new();
    let mut has_left_constructor = false;
    let mut is_this_on_top = false;
    for instruction in method.instructions() {
        let instruction = instruction?;
        forget_reads_after_jumps(&instruction, &mut found);
        if has_left_constructor || is_this_on_top && instruction.opcode == op::DUP {
            continue;
        }
        let is_on_this = std::mem::replace(&mut is_this_on_top, instruction.opcode == op::ALOAD_0);
        match instruction.opcode {
            op::PUTFIELD => {
                if let Some(field) = own_field(method, &instruction)? {
                    initialized.insert(field);
                }
            }
            op::GETFIELD if is_on_this => {
                let field = own_field(method, &instruction)?;
                let Some(field) = field.filter(|field| !initialized.contains(field)) else {
                    continue;
                };
                if let Some(bug) = check_read(method, &instruction, &field)? {
                    found.push((instruction.pc as i64, bug));
                    initialized.insert(field);
                }
            }
            op::INVOKESPECIAL | op::INVOKESTATIC | op::INVOKEVIRTUAL => {
                has_left_constructor = uses_object(method, &instruction)?;
            }
            _ => {}
        }
    }
    Ok(found)
}

/// Code before the target of a jump may run first.
fn forget_reads_after_jumps(instruction: &Instruction, found: &mut Vec<(i64, BugInstance)>) {
    let cases = instruction.switch_targets().map(|(default, cases)| (Some(default), cases));
    let (target, cases) = cases.unwrap_or_else(|| (instruction.branch_target(), Vec::new()));
    if let Some(first) = target.into_iter().chain(cases).min() {
        found.retain(|(pc, _)| *pc < first);
    }
}

fn own_field(method: &MethodContext, instruction: &Instruction) -> Result<Option<MemberId>> {
    let field = method.member(instruction)?;
    let is_own = field.class == method.class.class.name;
    Ok(is_own.then(|| MemberId::declared(field, false)))
}

/// Whether a call may use the object, so that it is no longer clear what has a value.
fn uses_object(method: &MethodContext, call: &Instruction) -> Result<bool> {
    let MemberRef { class, name, .. } = method.member(call)?;
    let is_own = class == method.class.class.name;
    Ok(match call.opcode {
        op::INVOKESPECIAL => name != "<init>" || is_own,
        op::INVOKESTATIC => name == "doPrivileged" && class == "java/security/AccessController",
        _ => is_own || name == "start",
    })
}

fn check_read(
    method: &MethodContext,
    instruction: &Instruction,
    field: &MemberId,
) -> Result<Option<BugInstance>> {
    let class = method.class;
    let next = method.opcode_after(instruction);
    let declared = field.find_in(&class.class.fields);
    let is_declared = declared.is_some_and(|field| field.access & ACC_STATIC == 0);
    let facts = facts(class, field);
    if next == Some(op::POP) || !is_declared || facts.is_container {
        return Ok(None);
    }
    let (name, descriptor) = (field.name.as_str(), field.descriptor.as_str());
    let ignored = method.ignored_parameter(name, descriptor)?;
    let intended = ignored.or_else(|| method.similar_parameter(name, descriptor));
    let priority = if facts.is_read { NORMAL_PRIORITY } else { LOW_PRIORITY };
    let priority = if intended.is_some() {
        (priority - 1).max(HIGH_PRIORITY)
    } else {
        // The original never raises it again before `new ...Exception`, though it means to.
        let is_unlikely = is_set_early_by_superclass(class) || next == Some(op::IFNONNULL);
        priority + i32::from(is_unlikely)
    };
    let mut bug = method.bug("UR_UNINIT_READ", priority);
    bug.annotations.push(class.known_field(field));
    let role = LocalVariableAnnotation::DID_YOU_MEAN_ROLE;
    let suggestion = intended.map(|variable| LocalVariableAnnotation { role, ..variable });
    bug.annotations.extend(suggestion.map(BugAnnotation::LocalVariable));
    method.add_line(instruction.pc, &mut bug);
    Ok(Some(bug))
}

struct Facts {
    /// Also for fields with an annotation for injection, which the original checks here again.
    is_container: bool,
    is_read: bool,
}

fn facts(class: &ClassContext, field: &MemberId) -> Facts {
    let uses = class.shared.field_uses.borrow();
    Facts {
        is_container: uses.container_fields.contains(field),
        is_read: uses.read.contains(field),
    }
}

fn is_set_early_by_superclass(class: &ClassContext) -> bool {
    let calls = class.shared.stack.fields.constructor_calls.borrow();
    calls.superclass_calls_overridden(&class.shared.classes, &class.class.name)
}
