//! What `toString` of BCEL's `StackMap` returns.

use super::constants::value;
use crate::classfile::reader::{ParseError, Reader, Result};
use crate::classfile::ConstantPool;
use crate::java::LINE_END;

const TYPE_NAMES: [&str; 9] =
    ["Bogus", "Integer", "Float", "Double", "Long", "Null", "InitObject", "Object", "NewObject"];
const OBJECT: usize = 7;
const NEW_OBJECT: usize = 8;

pub fn text(r: &mut Reader, pool: &ConstantPool) -> Result<String> {
    let mut offset = -1;
    let frames = r.list(|r| {
        let (delta, frame) = frame(r, pool)?;
        offset += i32::from(delta) + 1;
        Ok(format!("{LINE_END}@{offset:03} {frame}"))
    })?;
    Ok(format!("StackMap({})", frames.join(", ")))
}

fn frame(r: &mut Reader, pool: &ConstantPool) -> Result<(u16, String)> {
    let kind = r.u8()?;
    let (name, delta, locals, stack) = match kind {
        0..=63 => ("SAME".to_owned(), kind.into(), 0, 0),
        64..=127 => ("SAME_LOCALS_1_STACK".to_owned(), u16::from(kind) - 64, 0, 1),
        247 => ("SAME_LOCALS_1_STACK_EXTENDED".to_owned(), r.u16()?, 0, 1),
        248..=250 => (format!("CHOP {}", 251 - kind), r.u16()?, 0, 0),
        251 => ("SAME_EXTENDED".to_owned(), r.u16()?, 0, 0),
        252..=254 => (format!("APPEND {}", kind - 251), r.u16()?, kind - 251, 0),
        255 => {
            let delta = r.u16()?;
            let locals = r.list(|r| verification_type(r, pool))?;
            let stack = r.list(|r| verification_type(r, pool))?;
            return Ok((delta, describe("FULL", delta, &locals, &stack)));
        }
        _ => return Err(ParseError::BadElementTag(kind)),
    };
    let mut read = |count| (0..count).map(|_| verification_type(r, pool)).collect::<Result<Vec<_>>>();
    let (locals, stack) = (read(locals)?, read(stack)?);
    Ok((delta, describe(&name, delta, &locals, &stack)))
}

fn describe(name: &str, delta: u16, locals: &[String], stack: &[String]) -> String {
    let mut out = format!("({name}, offset delta={delta}");
    for (label, types) in [("locals", locals), ("stack items", stack)] {
        if !types.is_empty() {
            out += &format!(", {label}={{{}}}", types.join(", "));
        }
    }
    out + ")"
}

fn verification_type(r: &mut Reader, pool: &ConstantPool) -> Result<String> {
    let tag = r.u8()?;
    let kind = usize::from(tag);
    let name = TYPE_NAMES.get(kind).ok_or(ParseError::BadElementTag(tag))?;
    Ok(match kind {
        OBJECT => format!("(type={name}, class={})", value(pool, r.u16()?)?),
        NEW_OBJECT => format!("(type={name}, offset={})", r.u16()?),
        _ => format!("(type={name})"),
    })
}
