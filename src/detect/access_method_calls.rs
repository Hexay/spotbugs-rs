//! Port of `InefficientMemberAccess`: inner classes that use private fields of the outer class.

use std::rc::Rc;

use super::context::{is_synthetic, ClassContext};
use crate::analysis::MemberId;
use crate::bugs::{BugReporter, LOW_PRIORITY};
use crate::classfile::instructions::{op, Instructions};
use crate::classfile::reader::Result;
use crate::classfile::{ClassFile, Member, MemberRef};
use crate::stack::{argument_types, return_type};

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    if !class.class.name.contains('$') {
        return Ok(());
    }
    for method in class.methods_with_code() {
        for instruction in Instructions::new(&method.code.bytecode) {
            let instruction = instruction?;
            if instruction.opcode != op::INVOKESTATIC {
                continue;
            }
            let called = class.class.constants.member(instruction.index())?;
            if !called.name.starts_with("access$") || !may_access_field(called) {
                continue;
            }
            let field = accessed_field(class, called);
            if field.as_ref().is_some_and(|f| f.class != called.class || is_generated(class, f)) {
                continue;
            }
            let kind = "IMA_INEFFICIENT_MEMBER_ACCESS";
            let mut bug = method.bug_at(kind, LOW_PRIORITY, instruction.pc);
            bug.annotations.extend(field.map(|field| class.known_field(&field)));
            bugs.report(bug);
        }
    }
    Ok(())
}

/// Takes the outer object, and perhaps a value that it returns again.
fn may_access_field(called: MemberRef) -> bool {
    let arguments: Vec<&str> = argument_types(called.descriptor).collect();
    let owner = format!("L{};", called.class);
    match arguments[..] {
        [object] => object == owner,
        [object, value] => object == owner && value == return_type(called.descriptor),
        _ => false,
    }
}

/// `InnerClassAccessMap.getInnerClassAccess`, which only goes by the name of the method.
fn accessed_field(class: &ClassContext, called: MemberRef) -> Option<Rc<MemberId>> {
    let owner = class.shared.classes.get(called.class).ok()?;
    let mut named = owner.methods.iter().rev().filter(|method| method.name == called.name);
    named.find_map(|method| only_accessed_field(class, &owner, method))
}

fn only_accessed_field(
    class: &ClassContext,
    owner: &ClassFile,
    method: &Member,
) -> Option<Rc<MemberId>> {
    let instructions = Instructions::new(&method.code()?.bytecode).map_while(Result::ok);
    let mut accesses = instructions.filter(|i| (op::GETSTATIC..=op::PUTFIELD).contains(&i.opcode));
    let access = accesses.next().filter(|_| accesses.next().is_none())?;
    let is_static = matches!(access.opcode, op::GETSTATIC | op::PUTSTATIC);
    let is_load = matches!(access.opcode, op::GETSTATIC | op::GETFIELD);
    let named = owner.constants.member(access.index()).ok()?;
    let field = class.shared.stack.members.field(&class.shared.classes, named, is_static);

    let object = if is_static { String::new() } else { format!("L{};", owner.name) };
    let value = if is_load { "" } else { &field.descriptor };
    let returned = return_type(&method.descriptor);
    let is_valid = method.descriptor.starts_with(&format!("({object}{value})"))
        && (returned == "V" || returned == field.descriptor);
    is_valid.then_some(field)
}

fn is_generated(class: &ClassContext, field: &MemberId) -> bool {
    let owner = class.shared.classes.get(&field.class);
    let declared = owner.as_ref().ok().and_then(|owner| field.find_in(&owner.fields));
    declared.is_some_and(is_synthetic)
}
