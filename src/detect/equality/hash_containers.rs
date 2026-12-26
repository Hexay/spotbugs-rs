//! Port of the part of `FindHEmismatch` that looks for objects in hash tables.

use std::collections::HashSet;

use crate::bugs::{BugAnnotation, BugInstance, BugReporter, TypeAnnotation, NORMAL_PRIORITY};
use crate::classfile::descriptor::argument_count;
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::classfile::{Attribute, MemberRef};
use crate::detect::context::{ClassContext, Shared, ACC_ABSTRACT, ACC_INTERFACE};
use crate::detect::method_context::MethodContext;
use crate::java::{hash_all, string_hash, JavaHash, JavaHashMap};
use crate::stack::OpcodeStack;
use crate::types::Type;

const PUT: &str = "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;";
const DECLARED: &str = "HE_SIGNATURE_DECLARES_HASHING_OF_UNHASHABLE_CLASS";
const USED: &str = "HE_USE_OF_UNHASHABLE_CLASS";

/// Bugs that only count if their class turns out to have no usable `hashCode`.
#[derive(Default)]
pub struct HashedClasses {
    /// Slashed.
    unhashable: HashSet<String>,
    /// Only the last bug for each key is reported.
    potential: JavaHashMap<PotentialBug, BugInstance>,
}

#[derive(PartialEq, Eq)]
struct PotentialBug {
    kind: &'static str,
    /// Slashed.
    class: String,
}

impl JavaHash for PotentialBug {
    fn java_hash(&self) -> i32 {
        hash_all(&[string_hash(self.kind), string_hash(&self.class.replace('/', "."))])
    }
}

pub fn report(this: &mut HashedClasses, _: &Shared, bugs: &mut BugReporter) {
    for (key, bug) in this.potential.iter() {
        if this.unhashable.contains(&key.class) {
            bugs.report(bug.clone());
        }
    }
}

impl HashedClasses {
    pub fn add_unhashable(&mut self, class: &str) {
        self.unhashable.insert(class.to_owned());
    }

    pub fn visit(&mut self, class: &ClassContext) -> Result<()> {
        for field in &class.class.fields {
            self.add_declared(class, &field.attributes, |priority| {
                let mut bug = class.bug(DECLARED, priority);
                bug.annotations.push(BugAnnotation::Field(class.field_annotation(field)));
                bug
            });
        }
        for method in &class.class.methods {
            self.add_declared(class, &method.attributes, |priority| {
                let mut bug = BugInstance::new(DECLARED, priority);
                class.add_class_and_method(method, &mut bug);
                bug
            });
        }
        for method in class.methods_with_code() {
            self.visit_calls(&method)?;
        }
        self.add_declared(class, &class.class.attributes, |priority| {
            let mut bug = class.bug(DECLARED, priority);
            bug.annotations.push(BugAnnotation::Class(class.annotation()));
            bug
        });
        Ok(())
    }

    fn add_declared(
        &mut self,
        class: &ClassContext,
        attributes: &[Attribute],
        bug: impl FnOnce(i32) -> BugInstance,
    ) {
        let signature = attributes.iter().find_map(|attribute| match attribute {
            Attribute::Signature(signature) => Some(signature),
            _ => None,
        });
        let Some(hashed) = signature.and_then(|signature| hashed_class(signature)) else { return };
        let Some(priority) = class_priority(class, hashed) else { return };
        // Every signature with such a class contains `Hash`.
        let mut bug = bug(priority - 1);
        bug.annotations.push(unhashable_type(class, hashed));
        self.potential.insert(PotentialBug { kind: DECLARED, class: hashed.to_owned() }, bug);
    }

    fn visit_calls(&mut self, method: &MethodContext) -> Result<()> {
        let mut scan = method.stack_scan();
        while let Some(at) = scan.next()? {
            if !matches!(at.opcode(), op::INVOKEVIRTUAL | op::INVOKEINTERFACE) {
                continue;
            }
            let called = method.member(&at.instruction)?;
            let depth = hashed_argument(method.class, called, scan.stack.depth());
            let Some(hashed) = depth.and_then(|depth| object_class(&scan.stack, depth)) else {
                continue;
            };
            let Some(priority) = class_priority(method.class, &hashed) else { continue };
            let container = scan.stack.item(argument_count(called.descriptor));
            let container = container.borrow().signature.clone();
            if ["Tree", "Sorted", "SkipList"].iter().any(|name| container.contains(name)) {
                continue;
            }
            let mut bug = method.bug(USED, priority - i32::from(container.contains("Hash")));
            bug.annotations.push(unhashable_type(method.class, &hashed));
            bug.annotations.push(method.called_method(&at, &scan.stack)?);
            method.add_line(at.instruction.pc, &mut bug);
            self.potential.insert(PotentialBug { kind: USED, class: hashed }, bug);
        }
        Ok(())
    }
}

/// The depth in the stack of the argument whose hash code a call needs.
fn hashed_argument(class: &ClassContext, called: MemberRef, depth: usize) -> Option<usize> {
    let is_hashing = |interface| {
        called.class.contains("Hash") && class.shared.classes.is_subtype(called.class, interface)
    };
    let is_map = matches!(
        called.class,
        "java/util/Map"
            | "java/util/HashMap"
            | "java/util/LinkedHashMap"
            | "java/util/concurrent/ConcurrentHashMap"
    );
    if is_map || is_hashing("java/util/Map") {
        return match called.name {
            "put" if called.descriptor == PUT && depth >= 3 => Some(1),
            "get" | "remove"
                if called.descriptor.starts_with("(Ljava/lang/Object;)") && depth >= 2 =>
            {
                Some(0)
            }
            _ => None,
        };
    }
    let is_set = matches!(called.class, "java/util/Set" | "java/util/HashSet");
    if !is_set && !is_hashing("java/util/Set") {
        return None;
    }
    let is_checked = match called.name {
        "add" | "contains" => true,
        "remove" => called.descriptor == "(Ljava/lang/Object;)Z" && depth >= 2,
        _ => false,
    };
    is_checked.then_some(0)
}

fn object_class(stack: &OpcodeStack, depth: usize) -> Option<String> {
    let item = stack.item(depth);
    let signature = &item.borrow().signature;
    Some(signature.strip_prefix('L')?.strip_suffix(';')?.to_owned())
}

/// `None` for classes that are missing or part of `java.lang`.
fn class_priority(class: &ClassContext, hashed: &str) -> Option<i32> {
    if hashed.starts_with("java/lang") {
        return None;
    }
    let classes = &class.shared.classes;
    let hashed_class = classes.problems.check(classes.java_class(hashed))?;
    let is_abstract = hashed_class.access & (ACC_ABSTRACT | ACC_INTERFACE) != 0;
    let is_foreign = !classes.is_app_class(hashed);
    Some(NORMAL_PRIORITY + i32::from(is_foreign) + i32::from(is_abstract))
}

fn unhashable_type(class: &ClassContext, hashed: &str) -> BugAnnotation {
    class.described_type(&Type::of_class(hashed), TypeAnnotation::UNHASHABLE_ROLE)
}

/// `findHashedClassInSignature`: the first type argument of the first hash table.
fn hashed_class(signature: &str) -> Option<&str> {
    find_argument(signature, "HashMap<L", true)
        .or_else(|| find_argument(signature, "Hashtable<L", false))
        .or_else(|| find_argument(signature, "HashSet<L", true))
}

/// `excludes_identity` is for `IdentityHashMap`.
fn find_argument<'s>(
    signature: &'s str,
    container: &str,
    excludes_identity: bool,
) -> Option<&'s str> {
    signature.match_indices(container).find_map(|(start, _)| {
        if excludes_identity && matches!(signature[..start].chars().next_back(), None | Some('y')) {
            return None;
        }
        let rest = &signature[start + container.len()..];
        let end = rest.find([';', '<'])?;
        rest[end..].starts_with(';').then_some(&rest[..end])
    })
}

#[cfg(test)]
mod tests {
    use super::hashed_class;

    #[test]
    fn finds_hashed_classes() {
        assert_eq!(hashed_class("Ljava/util/HashMap<La/B;Lc/D;>;"), Some("a/B"));
        assert_eq!(hashed_class("Ljava/util/IdentityHashMap<La/B;Lc/D;>;"), None);
        assert_eq!(hashed_class("Ljava/util/HashSet<Ljava/util/List<La/B;>;>;"), None);
        assert_eq!(hashed_class("Ljava/util/Hashtable<La/B;Lc/D;>;"), Some("a/B"));
    }
}
