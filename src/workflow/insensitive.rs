//! Port of `VersionInsensitiveBugComparator`, which compares neither lines nor what a compiler may
//! change. It is not transitive, because a local variable without a name is equal to all others.

use std::cmp::Ordering;

use super::sloppy::Renames;
use crate::bugs::{BugAnnotation, BugInstance};
use crate::java::compare_strings;

#[derive(Default)]
pub struct Insensitive {
    pub renames: Renames,
    /// Only the abbreviation of the pattern counts.
    pub ignores_kind: bool,
    pub compares_priority: bool,
}

impl Insensitive {
    pub fn compare(&self, a: &BugInstance, b: &BugInstance) -> Ordering {
        compare_strings(&a.pattern.abbrev, &b.pattern.abbrev)
            .then_with(|| match self.ignores_kind {
                true => Ordering::Equal,
                false => compare_strings(&a.pattern.kind, &b.pattern.kind),
            })
            .then_with(|| match self.compares_priority {
                true => a.priority.cmp(&b.priority),
                false => Ordering::Equal,
            })
            .then_with(|| self.compare_annotations(&a.annotations, &b.annotations))
    }

    fn compare_annotations(&self, a: &[BugAnnotation], b: &[BugAnnotation]) -> Ordering {
        let is_compared =
            |a: &&BugAnnotation| matches!(a, BugAnnotation::LocalVariable(_)) || a.is_significant();
        let mut a = a.iter().filter(is_compared).peekable();
        let mut b = b.iter().filter(is_compared).peekable();
        while let (Some(mut left), Some(mut right)) = (a.peek().copied(), b.peek().copied()) {
            (a.next(), b.next());
            while class_name(left) != class_name(right) {
                if let Some(next) = a.next_if(|_| !left.is_significant()) {
                    left = next;
                } else if let Some(next) = b.next_if(|_| !right.is_significant()) {
                    right = next;
                } else {
                    return class_name(left).cmp(class_name(right));
                }
            }
            let order = self.compare_same_class(left, right);
            if order.is_ne() {
                return order;
            }
        }
        if b.any(BugAnnotation::is_significant) {
            Ordering::Less
        } else if a.any(BugAnnotation::is_significant) {
            Ordering::Greater
        } else {
            Ordering::Equal
        }
    }

    fn compare_same_class(&self, a: &BugAnnotation, b: &BugAnnotation) -> Ordering {
        use BugAnnotation::*;
        match (a, b) {
            (Class(a), Class(b)) => {
                compare_strings(self.renames.class(&a.class_name), self.renames.class(&b.class_name))
            }
            (Method(a), Method(b)) => self.renames.compare_methods(a, b),
            (Field(a), Field(b)) => self.renames.compare_fields(a, b),
            (String(a), String(b)) => compare_strings(&a.value, &b.value),
            (LocalVariable(a), LocalVariable(b)) if a.name == "?" || b.name == "?" => Ordering::Equal,
            (LocalVariable(a), LocalVariable(b)) => compare_strings(&a.name, &b.name),
            (Type(a), Type(b)) => compare_strings(
                &self.renames.signature(&a.descriptor),
                &self.renames.signature(&b.descriptor),
            ),
            (Int(a), Int(b)) => a.value.wrapping_sub(b.value).cmp(&0),
            _ => Ordering::Equal,
        }
    }
}

fn class_name(annotation: &BugAnnotation) -> &'static str {
    match annotation {
        BugAnnotation::Class(_) => "ClassAnnotation",
        BugAnnotation::Method(_) => "MethodAnnotation",
        BugAnnotation::Field(_) => "FieldAnnotation",
        BugAnnotation::SourceLine(_) => "SourceLineAnnotation",
        BugAnnotation::String(_) => "StringAnnotation",
        BugAnnotation::Int(_) => "IntAnnotation",
        BugAnnotation::LocalVariable(_) => "LocalVariableAnnotation",
        BugAnnotation::Type(_) => "TypeAnnotation",
    }
}
