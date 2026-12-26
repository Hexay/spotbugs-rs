//! Loading fields, and forgetting what was loaded from them.

use super::item::Item;
use super::kind::SpecialKind::{FileSeparatorString, NotSpecial};
use super::machine::OpcodeStack;
use super::operands::{At, Result};
use crate::analysis::FoundField;
use crate::classfile::instructions::op;

const ACC_PUBLIC: u16 = 0x0001;

impl OpcodeStack {
    pub(super) fn loaded_field(&self, at: &At, object_register: i32) -> Result<Item> {
        let fields = &at.subject.known.fields;
        let found = at.found_field()?;
        if let Some(field) = found.filter(|f| fields.is_complete() && f.access & ACC_PUBLIC == 0) {
            let mut value = fields.value(&field);
            value.set_loaded_from_field(Some(field.id), object_register);
            return Ok(value.at_pc(at.pc()));
        }
        let member = at.member()?;
        let value = Item::loaded_field(member.descriptor, at.field()?, object_register);
        let is_separator = at.opcode() == op::GETSTATIC
            && member.name == "separator"
            && member.class == "java/io/File";
        let kind = if is_separator { FileSeparatorString } else { NotSpecial };
        Ok(value.of_kind(kind).at_pc(at.pc()))
    }

    pub(super) fn forget_field(&mut self, field: Option<FoundField>) {
        let Some(field) = field else { return };
        for item in self.all_items() {
            let mut item = item.borrow_mut();
            if item.field() == Some(&*field.id) {
                item.set_loaded_from_field(None, -1);
            }
        }
    }
}
