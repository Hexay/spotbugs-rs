//! Port of `SerializableIdiom`.

mod facts;
mod fields;
mod methods;
mod stores;

use std::collections::HashMap;
use std::rc::Rc;

use super::context::{ClassContext, ACC_ABSTRACT};
use super::deep_subtypes::DeepSubtypes;
use crate::analysis::MemberId;
use crate::bugs::{BugInstance, BugReporter, HIGH_PRIORITY, LOW_PRIORITY, NORMAL_PRIORITY};
use crate::classfile::reader::Result;
use crate::java::JavaHashMap;
use crate::types::Type;
use facts::Facts;
use stores::ExternalReads;

/// The original skips enums and records, but visits their methods with what it knows about the
/// class before.
#[derive(Default)]
pub struct SerializableIdiom {
    facts: Facts,
    /// Reported unless the class has its own way of serialization.
    field_warnings: Vec<BugInstance>,
    /// Fields whose values may not be serializable, by name.
    suspicious_fields: HashMap<String, Rc<MemberId>>,
    transient_fields: JavaHashMap<Rc<MemberId>, Transient>,
    external_reads: ExternalReads,
}

#[derive(Default)]
struct Transient {
    /// Outside of constructors.
    updates: u32,
    is_set_in_constructor: bool,
    is_set_to_default: bool,
}

pub fn visit(
    state: &mut SerializableIdiom,
    class: &ClassContext,
    bugs: &mut BugReporter,
) -> Result<()> {
    let superclass = class.class.superclass.as_deref();
    let is_skipped = matches!(superclass, Some("java/lang/Enum" | "java/lang/Record"));
    if !is_skipped {
        state.facts = Facts::of(class);
        state.suspicious_fields.clear();
        state.transient_fields.clear();
    }
    state.facts.is_serialized_somewhere =
        class.shared.field_uses.borrow().serialized_classes.contains(&class.class.name);
    if !is_skipped {
        class.class.fields.iter().for_each(|field| fields::visit(state, class, field, bugs));
    }
    for method in &class.class.methods {
        methods::visit(state, class, method, bugs);
        if let Some(method) = class.method_with_code(method).filter(|_| state.facts.is_serializable)
        {
            stores::visit(state, &method, bugs)?;
        }
    }
    if !is_skipped {
        finish_class(state, class, bugs);
    }
    let facts = &state.facts;
    let has_own_format = facts.has_read_external && facts.has_write_external
        || facts.has_read_object && facts.has_write_object;
    let warnings = std::mem::take(&mut state.field_warnings);
    if !facts.is_abstract && !has_own_format {
        warnings.into_iter().for_each(|bug| bugs.report(bug));
    }
    Ok(())
}

/// `visitAfter(JavaClass)`
fn finish_class(state: &SerializableIdiom, class: &ClassContext, bugs: &mut BugReporter) {
    let facts = &state.facts;
    let is_abstract = class.class.access & ACC_ABSTRACT != 0;
    if facts.is_serializable
        && facts.has_transient_field
        && !facts.has_read_object
        && !facts.has_read_resolve
        && !facts.superclass_has_read_object
    {
        for (field, transient) in state.transient_fields.iter() {
            let priority = priority_of_transient(facts, class, field, transient, is_abstract);
            let mut bug = class.bug("SE_TRANSIENT_FIELD_NOT_RESTORED", priority);
            bug.annotations.push(class.known_field(field));
            bugs.report(bug);
        }
    }
    let is_checked = facts.is_serializable && !facts.is_externalizable;
    if is_checked && !facts.superclass_has_constructor && !facts.superclass_is_serializable {
        let priority = match facts {
            Facts { is_directly_serializable: true, .. } => HIGH_PRIORITY,
            Facts { has_transient_field: true, .. } => HIGH_PRIORITY,
            Facts { has_version_id: true, .. } => NORMAL_PRIORITY,
            _ => LOW_PRIORITY,
        };
        let priority = priority + i32::from(facts.is_rarely_serialized());
        bugs.report(class.bug("SE_NO_SUITABLE_CONSTRUCTOR", priority));
    }
    if facts.is_externalizable && !facts.has_public_constructor && !facts.is_abstract {
        let is_direct = facts.is_directly_externalizable;
        let priority = if is_direct { HIGH_PRIORITY } else { NORMAL_PRIORITY };
        bugs.report(class.bug("SE_NO_SUITABLE_CONSTRUCTOR_FOR_EXTERNALIZATION", priority));
    }
    if is_checked
        && !facts.is_anonymous
        && !facts.is_abstract
        && !facts.has_version_id
        && !facts.is_rarely_serialized()
    {
        let priority = NORMAL_PRIORITY
            + i32::from(class.class.name.ends_with("_Stub"))
            + i32::from(!facts.has_synthetic_member)
            - i32::from(facts.has_transient_field);
        bugs.report(class.bug("SE_NO_SERIALVERSIONID", priority));
    }
    if facts.synchronizes_write_object && !facts.has_synchronized_method {
        bugs.report(class.bug("WS_WRITEOBJECT_SYNC", LOW_PRIORITY));
    }
    if facts.is_externalizable && facts.has_read_external {
        state.external_reads.finish_class(bugs);
    }
}

fn priority_of_transient(
    facts: &Facts,
    class: &ClassContext,
    field: &MemberId,
    transient: &Transient,
    is_abstract: bool,
) -> i32 {
    let mut priority = NORMAL_PRIORITY - i32::from(transient.is_set_in_constructor);
    let doubts = [
        facts.is_gui_class,
        facts.is_ejb,
        facts.is_jsp,
        transient.updates < 3,
        transient.is_set_to_default,
        is_abstract,
    ];
    priority += doubts.into_iter().map(i32::from).sum::<i32>();
    if is_abstract {
        priority = priority.max(LOW_PRIORITY);
    }
    let likelihood =
        DeepSubtypes::new(class.shared).is_serializable(&Type::from_descriptor(&field.descriptor));
    priority + i32::from(likelihood.is_ok_and(|likelihood| likelihood < 0.6))
}
