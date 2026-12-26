//! What the `ldc` instructions push.

use std::rc::Rc;

use super::instruction::InvalidCode;
use crate::classfile::{Constant, ConstantPool};
use crate::types::Type;

/// Equal if the values are equal in Java. Numbers with a fraction are kept as bits.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Loadable {
    Int(i32),
    Float(u32),
    Long(i64),
    Double(u64),
    String(Rc<str>),
    /// A slashed class name or an array descriptor.
    Class(Rc<str>),
    Dynamic { bootstrap: u16, name_and_type: u16 },
    /// A method handle or a method type, which BCEL does not support.
    Unsupported,
}

impl Loadable {
    pub(super) fn resolve(constants: &ConstantPool, index: u16) -> Result<Self, InvalidCode> {
        Ok(match constants.get(index)? {
            Constant::Integer(value) => Self::Int(*value),
            Constant::Float(value) if value.is_nan() => Self::Float(f32::NAN.to_bits()),
            Constant::Float(value) => Self::Float(value.to_bits()),
            Constant::Long(value) => Self::Long(*value),
            Constant::Double(value) if value.is_nan() => Self::Double(f64::NAN.to_bits()),
            Constant::Double(value) => Self::Double(value.to_bits()),
            Constant::String(text) => Self::String(constants.utf8(*text)?.into()),
            Constant::Class(name) => Self::Class(constants.utf8(*name)?.into()),
            Constant::Dynamic { bootstrap, name_and_type } => {
                Self::Dynamic { bootstrap: *bootstrap, name_and_type: *name_and_type }
            }
            _ => Self::Unsupported,
        })
    }

    /// `getType` of the instruction; `None` if BCEL fails.
    pub fn pushed_type(&self) -> Option<Type> {
        Some(match self {
            Self::Int(_) => Type::INT,
            Self::Float(_) => Type::FLOAT,
            Self::Long(_) => Type::LONG,
            Self::Double(_) => Type::DOUBLE,
            Self::String(_) => Type::of_class("java.lang.String"),
            Self::Class(_) => Type::of_class("java.lang.Class"),
            Self::Dynamic { .. } => Type::object(),
            Self::Unsupported => return None,
        })
    }
}
