//! What an `access$` method of an inner class reads, writes or calls, as in `ClassParserUsingASM`.

use super::MemberId;
use crate::classfile::descriptor::argument_count;
use crate::classfile::instructions::{op, Instructions};
use crate::classfile::{ClassFile, Member, MemberRef};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Accessed {
    Field(MemberId),
    Method(MemberId),
}

/// `None` if the method does more than one thing.
pub fn accessed_member(class: &ClassFile, method: &Member) -> Option<Accessed> {
    if !method.name.starts_with("access$") {
        return None;
    }
    let mut first = None;
    let (mut fields, mut calls) = (0, 0);
    for instruction in Instructions::new(&method.code()?.bytecode) {
        let instruction = instruction.ok()?;
        let count = match instruction.opcode {
            op::GETSTATIC..=op::PUTFIELD => &mut fields,
            op::INVOKEVIRTUAL..=op::INVOKEINTERFACE => &mut calls,
            _ => continue,
        };
        *count += 1;
        if first.is_none() {
            first = Some((instruction.opcode, class.constants.member(instruction.index()).ok()?));
        }
    }
    let (opcode, member) = first?;
    if opcode >= op::INVOKEVIRTUAL {
        let id = MemberId::unresolved(member, opcode == op::INVOKESTATIC);
        return (calls == 1).then_some(Accessed::Method(id));
    }
    let is_static = matches!(opcode, op::GETSTATIC | op::PUTSTATIC);
    (fields == 1 && has_expected_parameters(&method.descriptor, member, is_static))
        .then(|| Accessed::Field(MemberId::unresolved(member, is_static)))
}

/// The first parameter must be the object even if the field is static, as in the original. So only
/// accesses to instance fields are found.
fn has_expected_parameters(descriptor: &str, field: MemberRef, is_static: bool) -> bool {
    let is_setter = descriptor.ends_with(")V");
    let value = if is_setter { field.descriptor } else { "" };
    let expected_count = usize::from(!is_static) + usize::from(is_setter);
    argument_count(descriptor) == expected_count
        && descriptor[1..].starts_with(&format!("L{};{value}", field.class))
}
