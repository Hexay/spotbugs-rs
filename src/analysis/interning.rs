//! Interns the class descriptors that the parsers create. Their order decides the order within a
//! hash bucket.

use super::class_name;
use super::DescriptorFactory;
use crate::asm::References;
use crate::classfile::{Attribute, ClassFile, InnerClass};

impl References for DescriptorFactory {
    fn class(&mut self, name: &str) {
        self.intern(name);
    }

    fn signature(&mut self, signature: &str) {
        self.intern_signature(signature);
    }

    fn class_constant(&mut self, name: &str) {
        if name.contains('[') {
            self.classes_in(name);
        } else if class_name::is_valid(name) {
            self.intern(name);
        }
    }

    /// `ClassParser.extractReferencedClassesFromSignature`
    fn classes_in(&mut self, mut signature: &str) {
        while let Some(start) = signature.find('L') {
            let Some(len) = signature[start..].find(';') else { return };
            let name = &signature[start + 1..start + len];
            if class_name::is_valid(name) {
                self.intern(name);
            }
            signature = &signature[start + len + 1..];
        }
    }
}

/// This class's own `InnerClasses` entry, if that names an outer class.
fn own_entry(class: &ClassFile) -> Option<&InnerClass> {
    class.attributes.iter().find_map(|a| match a {
        Attribute::InnerClasses(entries) => {
            entries.iter().find(|e| e.inner == class.name && e.outer.is_some())
        }
        _ => None,
    })
}

/// The flags of a member class, which in the original take the place of those of the class.
pub fn inner_class_flags(class: &ClassFile) -> Option<u16> {
    own_entry(class).map(|entry| entry.access)
}

/// `XClass.getImmediateEnclosingClass`
pub fn enclosing_class(class: &ClassFile) -> Option<&String> {
    let enclosing_method = class.attributes.iter().find_map(|a| match a {
        Attribute::EnclosingMethod { class, .. } => Some(class),
        _ => None,
    });
    own_entry(class).and_then(|entry| entry.outer.as_ref()).or(enclosing_method)
}
