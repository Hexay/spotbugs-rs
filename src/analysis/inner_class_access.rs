//! Port of `InnerClassAccessMap`: what the compiler's `access$` methods do with fields.

use std::rc::Rc;

use super::{Classes, FoundField, Members, MissingClass};
use crate::classfile::instructions::{op, Instructions};
use crate::classfile::{ClassFile, Member};

#[derive(Clone)]
pub struct FieldUse {
    pub field: Rc<FoundField>,
    pub is_load: bool,
}

/// An access method, found by its name only.
pub struct InnerClassAccess {
    pub descriptor: String,
    pub access: FieldUse,
}

/// The last access method with that name, if it is one.
pub fn inner_class_access(
    class: &str,
    name: &str,
    classes: &Classes,
    members: &Members,
) -> Result<Option<InnerClassAccess>, MissingClass> {
    if !name.starts_with("access$") {
        return Ok(None);
    }
    let class = classes.java_class(class)?;
    let mut candidates = class.methods.iter().rev().filter(|method| method.name == name);
    Ok(candidates.find_map(|method| {
        let access = field_access(&class, method, classes, members)?;
        Some(InnerClassAccess { descriptor: method.descriptor.clone(), access })
    }))
}

fn field_access(
    class: &ClassFile,
    method: &Member,
    classes: &Classes,
    members: &Members,
) -> Option<FieldUse> {
    let mut accesses = Vec::new();
    for instruction in Instructions::new(&method.code()?.bytecode) {
        let instruction = instruction.ok()?;
        if matches!(instruction.opcode, op::GETSTATIC..=op::PUTFIELD) {
            accesses.push((instruction.opcode, instruction.index()));
        }
    }
    let [(opcode, index)] = accesses[..] else { return None };
    let is_static = matches!(opcode, op::GETSTATIC | op::PUTSTATIC);
    let is_load = matches!(opcode, op::GETSTATIC | op::GETFIELD);
    let member = class.constants.member(index).ok()?;
    let field = members.field_with_access(classes, member, is_static);

    let (parameters, result) = method.descriptor.split_once(')')?;
    let receiver = if is_static { String::new() } else { format!("L{};", class.name) };
    let stored = if is_load { "" } else { member.descriptor };
    let is_valid = parameters.strip_prefix('(') == Some(&format!("{receiver}{stored}"))
        && (result == "V" || result == member.descriptor);
    is_valid.then(|| FieldUse { field: field.into(), is_load })
}
