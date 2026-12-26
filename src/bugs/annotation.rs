//! Port of `BugAnnotation`: the parts a bug report is made of.

use std::cmp::Ordering;

use super::message_format::{format_message, has_abridged_messages};
use super::signature::{package_of, shorten, simple_name};
use super::{
    Catalog, ClassAnnotation, FieldAnnotation, IntAnnotation, LocalVariableAnnotation,
    MethodAnnotation, SourceLine, StringAnnotation, TypeAnnotation,
};
use crate::java::{compare_strings, string_hash};

#[derive(Debug, Clone)]
pub enum BugAnnotation {
    Class(ClassAnnotation),
    Method(MethodAnnotation),
    Field(FieldAnnotation),
    SourceLine(SourceLine),
    String(StringAnnotation),
    Int(IntAnnotation),
    LocalVariable(LocalVariableAnnotation),
    Type(TypeAnnotation),
}

impl BugAnnotation {
    /// `BugInstance.addString`
    pub fn string(value: &str) -> Self {
        Self::String(StringAnnotation::from_raw(value))
    }

    /// `addString(...).describe(role)`
    pub fn string_with_role(value: &str, role: &'static str) -> Self {
        Self::String(StringAnnotation { role, ..StringAnnotation::from_raw(value) })
    }

    /// `addInt(...).describe(role)`
    pub fn int_with_role(value: i32, role: &'static str) -> Self {
        Self::Int(IntAnnotation { value, role })
    }

    pub fn role(&self) -> &'static str {
        match self {
            Self::Class(c) => c.role,
            Self::Method(m) => m.role,
            Self::Field(f) => f.role,
            Self::SourceLine(s) => s.role,
            Self::String(s) => s.role,
            Self::Int(i) => i.role,
            Self::LocalVariable(v) => v.role,
            Self::Type(t) => t.role,
        }
    }

    /// `None` when the annotation does not know the key.
    pub fn format(&self, key: &str, primary: Option<&ClassAnnotation>) -> Option<String> {
        let is_member = matches!(self, Self::Class(_) | Self::Method(_) | Self::Field(_));
        let is_abridged = is_member && key.is_empty() && primary.is_some() && has_abridged_messages();
        let key = if is_abridged { "givenClass" } else { key };
        match self {
            Self::Class(c) => {
                format_member(key, &c.class_name, primary).or_else(|| c.format(key, primary))
            }
            Self::Method(m) => {
                format_member(key, &m.class_name, primary).or_else(|| m.format(key, primary))
            }
            Self::Field(f) => {
                format_member(key, &f.class_name, primary).or_else(|| f.format(key, primary))
            }
            Self::SourceLine(line) => line.format(key),
            Self::String(s) => Some(s.value.clone()),
            Self::Int(i) => Some(i.format(key)),
            Self::LocalVariable(v) => Some(v.format(key)),
            Self::Type(t) => t.format(key, primary),
        }
    }

    /// Whether the annotation is part of the instance hash.
    pub fn is_in_hash(&self) -> bool {
        matches!(self, Self::Int(_) | Self::LocalVariable(_)) || self.is_significant()
    }

    pub fn is_significant(&self) -> bool {
        const INSIGNIFICANT_METHODS: [&str; 5] = [
            "METHOD_DANGEROUS_TARGET",
            "METHOD_DANGEROUS_TARGET_ACTUAL_GUARANTEED_NULL",
            "METHOD_SAFE_TARGET",
            "METHOD_EQUALS_USED",
            "METHOD_COMPUTED_IN",
        ];
        match self {
            Self::Class(c) => c.role != "CLASS_SUBCLASS",
            Self::Method(m) => !INSIGNIFICANT_METHODS.contains(&m.role),
            Self::Field(_) | Self::String(_) | Self::Type(_) => true,
            Self::SourceLine(_) => false,
            Self::Int(i) => i.is_significant(),
            Self::LocalVariable(v) => v.is_significant(),
        }
    }

    /// The text of the `Message` element, e.g. `In class a.B`.
    pub fn message(&self) -> String {
        let role = match self {
            Self::SourceLine(s) if s.role == SourceLine::DEFAULT_ROLE && s.is_unknown() => {
                "SOURCE_LINE_DEFAULT_UNKNOWN_LINE"
            }
            _ => self.role(),
        };
        format_message(Catalog::get().role_format(role), std::slice::from_ref(self), None)
    }

    /// Port of the `equals` methods, most of which ignore the role.
    pub fn is_equal(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Class(a), Self::Class(b)) => a.class_name == b.class_name,
            (Self::Method(a), Self::Method(b)) => a.is_same_method(b),
            (Self::Field(a), Self::Field(b)) => a.is_same_field(b),
            (Self::SourceLine(a), Self::SourceLine(b)) => a.is_equal(b),
            (Self::String(a), Self::String(b)) => a.value == b.value,
            (Self::Int(a), Self::Int(b)) => a.value == b.value,
            (Self::LocalVariable(a), Self::LocalVariable(b)) => a.name == b.name,
            (Self::Type(a), Self::Type(b)) => a.descriptor == b.descriptor,
            _ => false,
        }
    }

    /// Port of the `hashCode` methods.
    pub fn java_hash(&self) -> i32 {
        let sum = |parts: &[&String]| {
            parts.iter().fold(0i32, |sum, part| sum.wrapping_add(string_hash(part)))
        };
        match self {
            Self::Class(c) => string_hash(&c.class_name),
            Self::Method(m) => sum(&[&m.class_name, &m.name, &m.signature]),
            Self::Field(f) => sum(&[&f.class_name, &f.name, &f.signature]),
            Self::SourceLine(line) => line.java_hash(),
            Self::String(s) => string_hash(&s.value),
            Self::Int(i) => i.value,
            Self::LocalVariable(v) => string_hash(&v.name),
            Self::Type(t) => string_hash(&t.descriptor),
        }
    }

    pub fn compare(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Self::Class(a), Self::Class(b)) => compare_strings(&a.class_name, &b.class_name),
            (Self::Method(a), Self::Method(b)) => compare_members(
                [&a.class_name, &a.name, &a.signature],
                [&b.class_name, &b.name, &b.signature],
            ),
            (Self::Field(a), Self::Field(b)) => compare_members(
                [&a.class_name, &a.name, &a.signature],
                [&b.class_name, &b.name, &b.signature],
            ),
            (Self::SourceLine(a), Self::SourceLine(b)) => a.compare(b),
            (Self::String(a), Self::String(b)) => compare_strings(&a.value, &b.value),
            (Self::Int(a), Self::Int(b)) => a.value.wrapping_sub(b.value).cmp(&0),
            (Self::LocalVariable(a), Self::LocalVariable(b)) => compare_strings(&a.name, &b.name),
            (Self::Type(a), Self::Type(b)) => compare_strings(&a.descriptor, &b.descriptor),
            _ => self.java_class().cmp(other.java_class()),
        }
    }

    /// Annotations of different types sort by the name of their Java class.
    fn java_class(&self) -> &'static str {
        match self {
            Self::Class(_) => "ClassAnnotation",
            Self::Method(_) => "MethodAnnotation",
            Self::Field(_) => "FieldAnnotation",
            Self::SourceLine(_) => "SourceLineAnnotation",
            Self::String(_) => "StringAnnotation",
            Self::Int(_) => "IntAnnotation",
            Self::LocalVariable(_) => "LocalVariableAnnotation",
            Self::Type(_) => "TypeAnnotation",
        }
    }
}

/// Keys that every `PackageMemberAnnotation` understands.
fn format_member(key: &str, class: &str, primary: Option<&ClassAnnotation>) -> Option<String> {
    Some(match key {
        "class.givenClass" => shorten(package_of(&primary?.class_name), class).to_owned(),
        "simpleClass" => simple_name(class).to_owned(),
        "class" => class.to_owned(),
        "package" => package_of(class).to_owned(),
        _ => return None,
    })
}

fn compare_members(a: [&str; 3], b: [&str; 3]) -> Ordering {
    let orders = a.into_iter().zip(b).map(|(a, b)| compare_strings(a, b));
    orders.into_iter().find(|order| order.is_ne()).unwrap_or(Ordering::Equal)
}
