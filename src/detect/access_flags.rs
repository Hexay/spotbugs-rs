//! The modifiers of classes, fields and methods, and what follows from them.

use crate::classfile::{Attribute, Member};

pub const ACC_PUBLIC: u16 = 0x0001;
pub const ACC_PRIVATE: u16 = 0x0002;
pub const ACC_PROTECTED: u16 = 0x0004;
pub const ACC_STATIC: u16 = 0x0008;
pub const ACC_FINAL: u16 = 0x0010;
/// On methods.
pub const ACC_SYNCHRONIZED: u16 = 0x0020;
/// On fields.
pub const ACC_VOLATILE: u16 = 0x0040;
/// On methods.
pub const ACC_BRIDGE: u16 = 0x0040;
pub const ACC_TRANSIENT: u16 = 0x0080;
pub const ACC_INTERFACE: u16 = 0x0200;
pub const ACC_ABSTRACT: u16 = 0x0400;
pub const ACC_SYNTHETIC: u16 = 0x1000;
pub const ACC_ENUM: u16 = 0x4000;

/// `MemberUtils.isMainMethod`
pub fn is_main_method(method: &Member) -> bool {
    method.access & ACC_PRIVATE == 0
        && method.name == "main"
        && matches!(method.descriptor.as_str(), "([Ljava/lang/String;)V" | "()V")
}

pub fn is_marked_synthetic(access: u16, attributes: &[Attribute]) -> bool {
    access & ACC_SYNTHETIC != 0 || attributes.iter().any(|a| matches!(a, Attribute::Synthetic))
}
