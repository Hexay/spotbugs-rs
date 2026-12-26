//! Port of `LoadedFieldSet`: the fields that a method uses.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use super::Knowledge;
use crate::analysis::{inner_class_access, FieldUse, FoundField, MemberId, MissingClass};
use crate::cfg::{Handle, Instruction, MethodCode};
use crate::classfile::instructions::op;

#[derive(Default)]
pub struct LoadedFields {
    fields: HashMap<Handle, FieldUse>,
    loaded: HashSet<Rc<MemberId>>,
}

impl LoadedFields {
    pub fn new(code: &MethodCode, knowledge: Knowledge) -> Self {
        let mut this = Self::default();
        for handle in code.handles() {
            let found = field_use(code.instruction(handle), knowledge);
            if let Some(found) = knowledge.classes.problems.check_anywhere(found).flatten() {
                if found.is_load {
                    this.loaded.insert(found.field.id.clone());
                }
                this.fields.insert(handle, found);
            }
        }
        this
    }

    pub fn get(&self, handle: Handle) -> Option<&FieldUse> {
        self.fields.get(&handle)
    }

    pub fn is_loaded(&self, field: &FoundField) -> bool {
        self.loaded.contains(&field.id)
    }
}

/// The field that an instruction uses, be it through one of the compiler's `access$` methods.
pub fn field_use(
    instruction: &Instruction,
    knowledge: Knowledge,
) -> Result<Option<FieldUse>, MissingClass> {
    let Some(member) = instruction.member() else { return Ok(None) };
    match instruction.opcode {
        op::GETSTATIC..=op::PUTFIELD => {
            let is_load = matches!(instruction.opcode, op::GETSTATIC | op::GETFIELD);
            let field = find_field(member, knowledge);
            Ok(field.map(|field| FieldUse { field: field.into(), is_load }))
        }
        op::INVOKESTATIC => accessed_field(member, knowledge),
        _ => Ok(None),
    }
}

/// `Hierarchy.findXField`
pub fn find_field(member: &MemberId, knowledge: Knowledge) -> Option<FoundField> {
    let Knowledge { classes, members, .. } = knowledge;
    let field = members.field_with_access(classes, MemberId::as_ref(member), member.is_static);
    field.id.is_resolved.then_some(field)
}

/// What a called `access$` method does with a field.
fn accessed_field(
    called: &MemberId,
    knowledge: Knowledge,
) -> Result<Option<FieldUse>, MissingClass> {
    let Knowledge { classes, members, .. } = knowledge;
    let found = inner_class_access(&called.class, &called.name, classes, members)?;
    Ok(found.filter(|found| found.descriptor == called.descriptor).map(|found| found.access))
}
