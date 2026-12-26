//! Port of `Utility.codeToString` and `Code.toString` of BCEL.

use super::attributes::Attribute;
use super::constants::value;
use super::signature::compact;
use super::{attributes, read_attributes};
use crate::classfile::op::*;
use crate::classfile::reader::{ParseError, Reader, Result};
use crate::classfile::{op, ConstantPool};

const TYPE_NAMES: [&str; 8] =
    ["boolean", "char", "float", "double", "byte", "short", "int", "long"];
const FIRST_TYPE: u8 = 4;

pub struct Code<'a> {
    max_stack: u16,
    max_locals: u16,
    instructions: &'a [u8],
    /// Start, end, handler and type.
    handlers: Vec<[u16; 4]>,
    pub attributes: Vec<Attribute<'a>>,
}

impl<'a> Code<'a> {
    pub fn read(data: &'a [u8], pool: &'a ConstantPool) -> Result<Self> {
        let r = &mut Reader::new(data);
        let (max_stack, max_locals) = (r.u16()?, r.u16()?);
        let length = r.u32()? as usize;
        Ok(Self {
            max_stack,
            max_locals,
            instructions: r.bytes(length)?,
            handlers: r.list(|r| Ok([r.u16()?, r.u16()?, r.u16()?, r.u16()?]))?,
            attributes: read_attributes(r, pool)?,
        })
    }

    pub fn text(&self, pool: &ConstantPool) -> Result<String> {
        let mut out = format!(
            "Code(maxStack = {}, maxLocals = {}, code_length = {})\n",
            self.max_stack,
            self.max_locals,
            self.instructions.len()
        );
        let r = &mut Reader::new(self.instructions);
        let mut is_wide = false;
        while r.position() < self.instructions.len() {
            let start = format!("{}:", r.position());
            out += &format!("{start:<6}{}\n", instruction(r, pool, &mut is_wide)?);
        }
        if !self.handlers.is_empty() {
            out += "\nException handler(s) = \nFrom\tTo\tHandler\tType\n";
        }
        for [start, end, handler, kind] in &self.handlers {
            let kind = match kind {
                0 => "<Any exception>(0)".to_owned(),
                index => format!("{}({index})", compact(pool.class_name(*index)?, false)),
            };
            out += &format!("{start}\t{end}\t{handler}\t{kind}\n");
        }
        if !self.attributes.is_empty() {
            out += "\nAttribute(s) = ";
        }
        for attribute in &self.attributes {
            out += &format!("\n{}:\n{}", attribute.name, attributes::text(attribute, pool)?);
        }
        Ok(out)
    }
}

fn instruction(r: &mut Reader, pool: &ConstantPool, is_wide: &mut bool) -> Result<String> {
    let start = r.position() as i32;
    let opcode = r.u8()?;
    let operands = match opcode {
        TABLESWITCH => table_switch(r, start)?,
        LOOKUPSWITCH => lookup_switch(r, start)?,
        IFEQ..=JSR | IFNULL | IFNONNULL => format!("\t\t#{}", start + i32::from(r.u16()? as i16)),
        GOTO_W | JSR_W => format!("\t\t#{}", start.wrapping_add(r.u32()? as i32)),
        ILOAD..=ALOAD | ISTORE..=ASTORE | RET => {
            let index = if std::mem::take(is_wide) { r.u16()? } else { r.u8()?.into() };
            format!("\t\t%{index}")
        }
        IINC if std::mem::take(is_wide) => format!("\t\t%{}\t{}", r.u16()?, r.u16()? as i16),
        IINC => format!("\t\t%{}\t{}", r.u8()?, r.u8()? as i8),
        WIDE => {
            *is_wide = true;
            "\t(wide)".to_owned()
        }
        NEWARRAY => {
            let kind = r.u8()?;
            let name = kind.checked_sub(FIRST_TYPE).and_then(|k| TYPE_NAMES.get(usize::from(k)));
            format!("\t\t<{}>", name.ok_or(ParseError::BadElementTag(kind))?)
        }
        GETSTATIC..=PUTFIELD | LDC_W | LDC2_W => constant(pool, "\t\t", r.u16()?)?,
        LDC => constant(pool, "\t\t", r.u8()?.into())?,
        INVOKEVIRTUAL..=INVOKESTATIC => constant(pool, "\t", r.u16()?)?,
        INVOKEINTERFACE => {
            format!("{}\t{}\t{}", constant(pool, "\t", r.u16()?)?, r.u8()?, r.u8()?)
        }
        INVOKEDYNAMIC => format!("{}\t{}{}", constant(pool, "\t", r.u16()?)?, r.u8()?, r.u8()?),
        NEW | CHECKCAST | ANEWARRAY => class(pool, "\t\t", r.u16()?, "")?,
        INSTANCEOF => class(pool, "\t", r.u16()?, "")?,
        MULTIANEWARRAY => {
            let index = r.u16()?;
            class(pool, "\t", index, &format!("\t{}", r.u8()?))?
        }
        BIPUSH => format!("\t\t{}", r.u8()? as i8),
        SIPUSH => format!("\t\t{}", r.u16()? as i16),
        opcode if opcode > JSR_W => return Err(ParseError::BadElementTag(opcode)),
        _ => String::new(),
    };
    Ok(op::name(opcode) + &operands)
}

fn constant(pool: &ConstantPool, tabs: &str, index: u16) -> Result<String> {
    Ok(format!("{tabs}{} ({index})", value(pool, index)?))
}

fn class(pool: &ConstantPool, tabs: &str, index: u16, dimensions: &str) -> Result<String> {
    let name = compact(pool.class_name(index)?, false);
    Ok(format!("{tabs}<{name}>{dimensions} ({index})"))
}

/// Skips the padding and returns the default target.
fn switch_start(r: &mut Reader, start: i32) -> Result<i32> {
    let padding = r.bytes(r.position().wrapping_neg() % 4)?;
    if padding.iter().any(|&byte| byte != 0) {
        // The original warns.
        return Err(ParseError::UnexpectedEof { offset: r.position() });
    }
    Ok(start.wrapping_add(r.u32()? as i32))
}

fn table_switch(r: &mut Reader, start: i32) -> Result<String> {
    let default = switch_start(r, start)?;
    let (low, high) = (r.u32()? as i32, r.u32()? as i32);
    let targets = (low..=high).map(|_| Ok(start.wrapping_add(r.u32()? as i32).to_string()));
    let targets = targets.collect::<Result<Vec<_>>>()?.join(", ");
    Ok(format!("\tdefault = {default}, low = {low}, high = {high}({targets})"))
}

fn lookup_switch(r: &mut Reader, start: i32) -> Result<String> {
    let default = switch_start(r, start)?;
    let count = r.u32()?;
    let pairs = (0..count).map(|_| {
        let value = r.u32()? as i32;
        Ok(format!("({value}, {})", start.wrapping_add(r.u32()? as i32)))
    });
    let pairs = pairs.collect::<Result<Vec<_>>>()?.join(", ");
    Ok(format!("\tdefault = {default}, npairs = {count} ({pairs})"))
}
