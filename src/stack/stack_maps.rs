//! Port of `StackMapAnalyzer`: what the `StackMapTable` of a method tells about jump targets.

use super::item::{Item, Items};
use super::jumps::{JumpEntry, JumpInfo};
use super::kind::SpecialKind;
use super::operands::{argument_types, Subject};
use crate::classfile::reader::{Reader, Result};
use crate::classfile::{Attribute, ConstantPool, ParseError};

const ACC_STATIC: u16 = 0x0008;

/// `None` without a usable table.
pub(super) fn jump_targets(subject: &Subject) -> Option<JumpInfo> {
    let data = subject.code.attributes.iter().find_map(|attribute| match attribute {
        Attribute::Other { name, data } if name == "StackMapTable" => Some(data),
        _ => None,
    })?;
    read(subject, &mut Reader::new(data)).ok()
}

fn read(subject: &Subject, reader: &mut Reader) -> Result<JumpInfo> {
    let constants = &subject.class.constants;
    let receiver = format!("L{};", subject.class.name);
    let receiver = Some(&*receiver).filter(|_| subject.method.access & ACC_STATIC == 0);
    let mut locals = Items::new();
    for signature in receiver.into_iter().chain(argument_types(&subject.method.descriptor)) {
        add_local(&mut locals, Item::type_only(signature));
    }
    let mut jumps = JumpInfo::new();
    let mut pc = 0;
    for _ in 0..reader.u16()? {
        let kind = reader.u8()?;
        pc += match kind {
            0..=63 => i32::from(kind),
            64..=127 => i32::from(kind) - 64,
            _ => reader.u16()?.into(),
        };
        let mut stack = Items::new();
        match kind {
            64..=127 | 247 => stack.push(Some(read_item(reader, constants)?.into_ref())),
            248..=250 => {
                for _ in kind..251 {
                    // The second word of a value is unset.
                    if let Some(None) = locals.pop() {
                        locals.pop();
                    }
                }
            }
            252..=254 => {
                for _ in 251..kind {
                    add_local(&mut locals, read_item(reader, constants)?);
                }
            }
            255 => {
                locals.clear();
                for _ in 0..reader.u16()? {
                    add_local(&mut locals, read_item(reader, constants)?);
                }
                for _ in 0..reader.u16()? {
                    stack.push(Some(read_item(reader, constants)?.into_ref()));
                }
            }
            _ => {}
        }
        if pc > 0 {
            jumps.insert(pc, JumpEntry::new(&locals, &stack));
        }
        pc += 1;
    }
    Ok(jumps)
}

fn add_local(locals: &mut Items, item: Item) {
    let is_wide = item.is_wide();
    locals.push(Some(item.into_ref()));
    if is_wide {
        locals.push(None);
    }
}

fn read_item(reader: &mut Reader, constants: &ConstantPool) -> Result<Item> {
    Ok(match reader.u8()? {
        1 => Item::type_only("I"),
        2 => Item::type_only("F"),
        3 => Item::type_only("D"),
        4 => Item::type_only("J"),
        5 => Item::null().of_kind(SpecialKind::TypeOnly),
        7 => match constants.class_name(reader.u16()?)? {
            array if array.starts_with('[') => Item::type_only(array),
            class => Item::type_only(&format!("L{class};")),
        },
        tag @ (0 | 6 | 8) => {
            if tag == 8 {
                reader.u16()?;
            }
            Item::type_only("Ljava/lang/Object;")
        }
        tag => return Err(ParseError::BadElementTag(tag)),
    })
}
