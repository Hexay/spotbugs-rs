//! What `toString` of BCEL's `AnnotationEntry` returns.

use super::constants::value;
use crate::classfile::reader::{ParseError, Reader, Result};
use crate::classfile::{Constant, ConstantPool};

pub fn read_all(r: &mut Reader, pool: &ConstantPool) -> Result<Vec<String>> {
    r.list(|r| annotation(r, pool))
}

fn annotation(r: &mut Reader, pool: &ConstantPool) -> Result<String> {
    let kind = pool.utf8(r.u16()?)?;
    let values = r.list(|r| {
        let name = pool.utf8(r.u16()?)?;
        Ok(format!("{name}={}", element(r, pool, false)?))
    })?;
    let values = if values.is_empty() { String::new() } else { format!("({})", values.join(", ")) };
    Ok(format!("@{kind}{values}"))
}

/// An array is written in two ways: by `toString` with braces, by `stringifyValue` with brackets.
fn element(r: &mut Reader, pool: &ConstantPool, has_braces: bool) -> Result<String> {
    let tag = r.u8()?;
    match tag {
        b'@' => return annotation(r, pool),
        b'[' => {
            let values = r.list(|r| element(r, pool, has_braces))?.join(",");
            return Ok(if has_braces { format!("{{{values}}}") } else { format!("[{values}]") });
        }
        _ => {}
    }
    let index = r.u16()?;
    Ok(match (tag, pool.get(index)?) {
        (b'e', _) => pool.utf8(r.u16()?)?.to_owned(),
        (b's' | b'c', _) => pool.utf8(index)?.to_owned(),
        (b'Z', Constant::Integer(value)) => (*value != 0).to_string(),
        (b'C', Constant::Integer(value)) => {
            char::from_u32(*value as u32 & 0xFFFF).unwrap_or('?').to_string()
        }
        (b'B' | b'S' | b'I' | b'J' | b'F' | b'D', _) => value(pool, index)?,
        _ => return Err(ParseError::BadElementTag(tag)),
    })
}
