use super::constant_pool::{Constant, ConstantPool};
use super::reader::{ParseError, Reader, Result};

#[derive(Debug, Clone, PartialEq)]
pub struct Annotation {
    /// Field descriptor of the annotation type, e.g. `Ljava/lang/Deprecated;`.
    pub descriptor: String,
    pub elements: Vec<(String, ElementValue)>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ElementValue {
    /// Primitive or string. The value of a string is a `Constant::Utf8`.
    Constant { tag: u8, value: Constant },
    Enum { descriptor: String, name: String },
    Class(String),
    Annotation(Annotation),
    Array(Vec<ElementValue>),
}

impl ElementValue {
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::Constant { tag: b's', value: Constant::Utf8(text) } => Some(text),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct TypeAnnotation {
    pub sort: u8,
    /// The index of the parameter, if `sort` is that of formal parameters.
    pub parameter: u8,
    /// Set when the annotation applies to the whole type rather than a nested part of it.
    pub whole_type: bool,
    pub annotation: Annotation,
}

/// Decodes a `Runtime(In)VisibleAnnotations` attribute.
pub fn read_annotations(data: &[u8], cp: &ConstantPool) -> Result<Vec<Annotation>> {
    Reader::new(data).list(|r| read_annotation(r, cp))
}

/// Decodes a `Runtime(In)VisibleParameterAnnotations` attribute.
pub fn read_parameter_annotations(data: &[u8], cp: &ConstantPool) -> Result<Vec<Vec<Annotation>>> {
    let r = &mut Reader::new(data);
    let count = r.u8()?;
    (0..count).map(|_| r.list(|r| read_annotation(r, cp))).collect()
}

/// Decodes a `Runtime(In)VisibleTypeAnnotations` attribute.
pub fn read_type_annotations(data: &[u8], cp: &ConstantPool) -> Result<Vec<TypeAnnotation>> {
    Reader::new(data).list(|r| {
        let sort = r.u8()?;
        let parameter = read_target_parameter(r, sort)?;
        let path_len = r.u8()? as usize;
        r.bytes(path_len * 2)?;
        let annotation = read_annotation(r, cp)?;
        Ok(TypeAnnotation { sort, parameter, whole_type: path_len == 0, annotation })
    })
}

/// Reads the target of a type annotation. The result is 0 if it is not a formal parameter.
fn read_target_parameter(r: &mut Reader, sort: u8) -> Result<u8> {
    let len = match sort {
        0x16 => return r.u8(),
        0x00 | 0x01 => 1,
        0x13..=0x15 => 0,
        0x40 | 0x41 => r.u16()? as usize * 6,
        0x47..=0x4B => 3,
        _ => 2,
    };
    r.bytes(len).map(|_| 0)
}

fn read_annotation(r: &mut Reader, cp: &ConstantPool) -> Result<Annotation> {
    Ok(Annotation {
        descriptor: cp.utf8(r.u16()?)?.to_owned(),
        elements: r.list(|r| Ok((cp.utf8(r.u16()?)?.to_owned(), read_value(r, cp)?)))?,
    })
}

fn read_value(r: &mut Reader, cp: &ConstantPool) -> Result<ElementValue> {
    let tag = r.u8()?;
    Ok(match tag {
        b'B' | b'C' | b'D' | b'F' | b'I' | b'J' | b'S' | b'Z' | b's' => {
            ElementValue::Constant { tag, value: cp.get(r.u16()?)?.clone() }
        }
        b'e' => ElementValue::Enum {
            descriptor: cp.utf8(r.u16()?)?.to_owned(),
            name: cp.utf8(r.u16()?)?.to_owned(),
        },
        b'c' => ElementValue::Class(cp.utf8(r.u16()?)?.to_owned()),
        b'@' => ElementValue::Annotation(read_annotation(r, cp)?),
        b'[' => ElementValue::Array(r.list(|r| read_value(r, cp))?),
        _ => return Err(ParseError::BadElementTag(tag)),
    })
}
