use std::rc::Rc;

use super::{SerializableIdiom, Transient};
use crate::analysis::{FoundField, MemberId, MissingClass};
use crate::bugs::{
    BugAnnotation, BugInstance, BugReporter, TypeAnnotation, LOW_PRIORITY, NORMAL_PRIORITY,
};
use crate::classfile::{Attribute, Member};
use crate::dataflow::type_of_field;
use crate::detect::context::{ClassContext, ACC_FINAL, ACC_STATIC, ACC_TRANSIENT};
use crate::detect::deep_subtypes::DeepSubtypes;

/// `visit(Field)`
pub fn visit(
    state: &mut SerializableIdiom,
    class: &ClassContext,
    field: &Member,
    bugs: &mut BugReporter,
) {
    if field.source_signature().is_some_and(|signature| signature.starts_with('T')) {
        return;
    }
    let id = Rc::new(MemberId::of_member(&class.class.name, field));
    let found = FoundField { id, access: field.access };
    let signature = class.shared.stack.fields.value(&found).signature;
    if state.facts.is_ejb && is_managed_by_container(class, &signature) {
        return;
    }
    let is_checked = state.facts.is_serializable && !state.facts.is_externalizable;
    // TODO: SE_TRANSIENT_FIELD_OF_NONSERIALIZABLE_CLASS, which needs a system property.
    if field.access & ACC_TRANSIENT != 0 {
        if is_checked {
            state.facts.has_transient_field = true;
            state.transient_fields.insert(found.id, Transient::default());
        }
    } else if is_checked
        && field.access & ACC_STATIC == 0
        && signature.contains('L')
        && !class.class_name.contains("ObjectStreamClass")
    {
        bugs.check_class(check_type(state, class, &found));
    }
    if !field.name.starts_with("this") && has_synthetic_attribute(field) {
        state.facts.has_synthetic_member = true;
    }
    if field.name == "serialVersionUID" && matches!(&*signature, "I" | "J") {
        check_version_id(state, class, field, &signature, bugs);
    }
}

/// Whether the attribute is there. The modifier does not count.
pub fn has_synthetic_attribute(member: &Member) -> bool {
    member.attributes.iter().any(|attribute| matches!(attribute, Attribute::Synthetic))
}

fn is_managed_by_container(class: &ClassContext, signature: &str) -> bool {
    const TYPES: [&str; 5] = [
        "ejb/SessionContext",
        "transaction/UserTransaction",
        "ejb/EJBHome",
        "ejb/EJBObject",
        "naming/Context",
    ];
    let name = signature.strip_prefix('L').and_then(|name| name.strip_suffix(';'));
    let classes = &class.shared.classes;
    name.is_some_and(|name| {
        TYPES.iter().any(|supertype| {
            classes.is_subtype(name, &format!("javax/{supertype}"))
                || classes.is_subtype(name, &format!("jakarta/{supertype}"))
        })
    })
}

fn check_type(
    state: &mut SerializableIdiom,
    class: &ClassContext,
    field: &FoundField,
) -> Result<(), MissingClass> {
    let kind = type_of_field(field, class.shared.knowledge());
    if !kind.is_reference() {
        return Ok(());
    }
    let deep = DeepSubtypes::new(class.shared);
    let likelihood = deep.is_serializable(&kind)?;
    if likelihood < 1.0 {
        state.suspicious_fields.insert(field.id.name.clone(), field.id.clone());
    }
    let facts = &state.facts;
    let is_outer_instance = field.id.name == "this$0";
    let mut bug;
    if likelihood < 0.9 {
        let problem = deep.least_serializable_component(&kind)?;
        let mut priority = facts.priority(likelihood, 0.0);
        if facts.is_meant_to_be_serialized() {
            if facts.is_rarely_serialized() {
                priority = priority.max(NORMAL_PRIORITY);
            }
        } else {
            if field.id.name.starts_with("this$") {
                priority = priority.max(NORMAL_PRIORITY);
            }
            if facts.has_outer_instance {
                priority += if facts.is_anonymous { 2 } else { 1 };
            }
            priority += i32::from(facts.is_rarely_serialized());
        }
        if is_outer_instance {
            bug = class.bug("SE_BAD_FIELD_INNER_CLASS", priority);
        } else {
            bug = class.bug("SE_BAD_FIELD", priority);
            bug.annotations.extend([
                class.known_field(&field.id),
                class.described_type(&problem, TypeAnnotation::FOUND_ROLE),
            ]);
        }
    } else if is_outer_instance && !facts.is_rarely_serialized() {
        let priority =
            if facts.is_directly_serializable { NORMAL_PRIORITY } else { LOW_PRIORITY };
        bug = class.bug("SE_INNER_CLASS", priority);
    } else {
        return Ok(());
    }
    state.field_warnings.push(bug);
    Ok(())
}

fn check_version_id(
    state: &mut SerializableIdiom,
    class: &ClassContext,
    field: &Member,
    signature: &str,
    bugs: &mut BugReporter,
) {
    let has = |flags| field.access & flags == flags;
    let (kind, priority) = if has(ACC_STATIC | ACC_FINAL) {
        state.facts.has_version_id = true;
        if signature != "I" {
            return;
        }
        ("SE_NONLONG_SERIALVERSIONID", LOW_PRIORITY)
    } else if !has(ACC_STATIC) {
        ("SE_NONSTATIC_SERIALVERSIONID", NORMAL_PRIORITY)
    } else {
        ("SE_NONFINAL_SERIALVERSIONID", NORMAL_PRIORITY)
    };
    let mut bug: BugInstance = class.bug(kind, priority);
    bug.annotations.push(BugAnnotation::Field(class.field_annotation(field)));
    bugs.report(bug);
}
