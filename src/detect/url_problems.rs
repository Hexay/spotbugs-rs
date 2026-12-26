//! Port of `URLProblems`: hashing or comparing a `URL` resolves its host name.

use super::context::ClassContext;
use super::method_context::MethodContext;
use crate::bugs::{
    BugAccumulator, BugAnnotation, BugInstance, BugReporter, HIGH_PRIORITY,
};
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::classfile::{Attribute, MemberRef};
use crate::stack::{At, OpcodeStack};

const COLLECTION: &str = "DMI_COLLECTION_OF_URLS";
const BAD_SIGNATURES: [&str; 3] =
    ["Hashtable<Ljava/net/URL", "Map<Ljava/net/URL", "Set<Ljava/net/URL"];

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    for field in &class.class.fields {
        for _ in 0..bad_signatures(&field.attributes) {
            let mut bug = class_bug(class);
            bug.annotations.push(BugAnnotation::Field(class.field_annotation(field)));
            bugs.report(bug);
        }
    }
    for method in &class.class.methods {
        for _ in 0..bad_signatures(&method.attributes) {
            let mut bug = BugInstance::new(COLLECTION, HIGH_PRIORITY);
            class.add_class_and_method(method, &mut bug);
            bugs.report(bug);
        }
    }
    for _ in 0..bad_signatures(&class.class.attributes) {
        let mut bug = class_bug(class);
        bug.annotations.push(BugAnnotation::Class(class.annotation()));
        bugs.report(bug);
    }

    if !class.class.constants.members().any(is_interesting) {
        return Ok(());
    }
    let mut found = BugAccumulator::default();
    for method in class.methods_with_code() {
        let mut scan = method.stack_scan();
        while let Some(at) = scan.next()? {
            if !matches!(at.opcode(), op::INVOKEVIRTUAL | op::INVOKEINTERFACE) {
                continue;
            }
            let called = class.class.constants.member(at.instruction.index())?;
            if uses_url_as_key(called, &scan.stack) {
                add(COLLECTION, &method, &at, &scan.stack, &mut found, bugs)?;
            }
            if at.opcode() == op::INVOKEVIRTUAL && is_blocking(called) {
                add("DMI_BLOCKING_METHODS_ON_URL", &method, &at, &scan.stack, &mut found, bugs)?;
            }
        }
    }
    found.report(bugs);
    Ok(())
}

fn class_bug(class: &ClassContext) -> BugInstance {
    let mut bug = BugInstance::new(COLLECTION, HIGH_PRIORITY);
    bug.annotations.push(BugAnnotation::Class(class.annotation()));
    bug
}

fn bad_signatures(attributes: &[Attribute]) -> usize {
    let signatures = attributes.iter().filter_map(|attribute| match attribute {
        Attribute::Signature(signature) => Some(signature),
        _ => None,
    });
    signatures.map(|s| BAD_SIGNATURES.iter().filter(|bad| s.contains(**bad)).count()).sum()
}

fn add(
    kind: &str,
    method: &MethodContext,
    at: &At,
    stack: &OpcodeStack,
    found: &mut BugAccumulator,
    bugs: &mut BugReporter,
) -> Result<()> {
    let mut bug = method.bug(kind, HIGH_PRIORITY);
    bug.annotations.push(method.called_method(at, stack)?);
    found.add(bug, method.accumulated_line_at(at.instruction.pc), bugs);
    Ok(())
}

fn uses_url_as_key(called: MemberRef, stack: &OpcodeStack) -> bool {
    let has_type = |offset, name: &str| *stack.item(offset).borrow().signature == *name;
    let is_used = |collection, target| {
        stack.depth() > target
            && has_type(target - 1, "Ljava/net/URL;")
            && has_type(target, collection)
    };
    matches!(called.name, "add" | "contains" | "remove") && is_used("Ljava/util/HashSet;", 1)
        || matches!(called.name, "containsKey" | "get" | "remove")
            && is_used("Ljava/util/HashMap;", 1)
        || called.name == "put" && is_used("Ljava/util/HashMap;", 2)
}

fn is_blocking(called: MemberRef) -> bool {
    called.class == "java/net/URL"
        && matches!(
            (called.name, called.descriptor),
            ("equals", "(Ljava/lang/Object;)Z") | ("hashCode", "()I")
        )
}

/// Classes without any such call are not looked at.
fn is_interesting(called: MemberRef) -> bool {
    is_blocking(called)
        || matches!(
            (called.name, called.descriptor),
            ("add" | "contains" | "remove" | "containsKey", "(Ljava/lang/Object;)Z")
                | ("get" | "remove", "(Ljava/lang/Object;)Ljava/lang/Object;")
                | ("put", "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;")
        )
}
