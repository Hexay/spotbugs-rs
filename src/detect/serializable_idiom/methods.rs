use super::facts::{READ_NO_DATA, READ_OBJECT, WRITE_OBJECT};
use super::fields::has_synthetic_attribute;
use super::SerializableIdiom;
use crate::bugs::{
    BugInstance, BugReporter, ClassAnnotation, HIGH_PRIORITY, LOW_PRIORITY, NORMAL_PRIORITY,
};
use crate::classfile::Member;
use crate::detect::context::{
    ClassContext, ACC_PRIVATE, ACC_PUBLIC, ACC_STATIC, ACC_SYNCHRONIZED,
};

const OBJECT_GETTER: &str = "()Ljava/lang/Object;";

/// `visit(Method)`
pub fn visit(
    state: &mut SerializableIdiom,
    class: &ClassContext,
    method: &Member,
    bugs: &mut BugReporter,
) {
    let facts = &mut state.facts;
    let has = |flag| method.access & flag != 0;
    let signature = (&*method.name, &*method.descriptor);
    if signature == ("<init>", "()V") && has(ACC_PUBLIC) {
        facts.has_public_constructor = true;
    }
    if method.name != "<init>" && has_synthetic_attribute(method) {
        facts.has_synthetic_member = true;
    }
    let is_serializable = facts.is_serializable;
    let mut report = |kind, priority| bugs.report(class.bug_in_method(kind, priority, method));
    // The descriptor of the second one is misspelled in the original.
    match signature {
        ("readExternal", "(Ljava/io/ObjectInput;)V") => facts.has_read_external = true,
        ("writeExternal", "(Ljava/io/Objectoutput;)V") => facts.has_write_external = true,
        ("readResolve", descriptor) if is_serializable && descriptor.starts_with("()") => {
            facts.has_read_resolve = true;
            if descriptor != OBJECT_GETTER {
                report("SE_READ_RESOLVE_MUST_RETURN_OBJECT", HIGH_PRIORITY);
            } else if has(ACC_STATIC) {
                report("SE_READ_RESOLVE_IS_STATIC", HIGH_PRIORITY);
            } else if has(ACC_PRIVATE) {
                check_subclasses(class, method).into_iter().for_each(|bug| bugs.report(bug));
            }
        }
        READ_OBJECT | READ_NO_DATA | WRITE_OBJECT if is_serializable => {
            facts.has_read_object |= signature == READ_OBJECT;
            facts.has_write_object |= signature == WRITE_OBJECT;
            if !has(ACC_PRIVATE) {
                let is_likely = !facts.is_externalizable;
                let priority = if is_likely { HIGH_PRIORITY } else { NORMAL_PRIORITY };
                report("SE_METHOD_MUST_BE_PRIVATE", priority);
            }
        }
        _ => {}
    }
    if !has(ACC_SYNCHRONIZED) {
        return;
    }
    match signature {
        READ_OBJECT if is_serializable => {
            let priority = if facts.is_externalizable { LOW_PRIORITY } else { NORMAL_PRIORITY };
            bugs.report(class.bug_in_method("RS_READOBJECT_SYNC", priority, method));
        }
        WRITE_OBJECT if is_serializable => facts.synchronizes_write_object = true,
        _ => facts.has_synchronized_method = true,
    }
}

/// Subclasses do not inherit a private `readResolve`.
fn check_subclasses(class: &ClassContext, method: &Member) -> Option<BugInstance> {
    let shared = class.shared;
    let own_name = &class.class.name;
    let subtypes = shared.subtypes.all_in_order(&shared.classes, own_name);
    if subtypes.len() <= 1 {
        return None;
    }
    let kind = "SE_PRIVATE_READ_RESOLVE_NOT_INHERITED";
    let mut bug = class.bug_in_method(kind, NORMAL_PRIORITY, method);
    let mut is_missed = false;
    for name in subtypes.iter().filter(|name| *name != own_name) {
        let Ok(subclass) = shared.classes.get(name) else { continue };
        let replaces_itself = subclass.methods.iter().any(|m| {
            matches!(&*m.name, "readResolve" | "writeReplace")
                && m.descriptor == OBJECT_GETTER
                && m.access & ACC_STATIC == 0
        });
        if !replaces_itself {
            bug.annotations.push(class.described_class(name, ClassAnnotation::SUBCLASS_ROLE));
            is_missed = true;
        }
    }
    if is_missed {
        bug.priority = HIGH_PRIORITY;
    } else if class.class.access & ACC_PUBLIC == 0 {
        bug.priority = LOW_PRIORITY;
    }
    Some(bug)
}
