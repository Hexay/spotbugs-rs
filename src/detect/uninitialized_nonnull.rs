//! Port of `InitializeNonnullFieldsInConstructor`: non-null fields that a constructor forgets.

use std::collections::HashSet;

use super::context::{is_synthetic, ClassContext, ACC_STATIC};
use super::method_context::MethodContext;
use crate::analysis::{FoundField, MemberId};
use crate::bugs::{BugReporter, HIGH_PRIORITY, NORMAL_PRIORITY};
use crate::classfile::descriptor::argument_types;
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::classfile::MemberRef;
use crate::java::JavaHashMap;
use crate::nullness::{Element, NullnessAnnotation};
use crate::stack::{argument_count, At, OpcodeStack};

type FieldSet = JavaHashMap<MemberId, ()>;

/// The sets live as long as the detector, because their order depends on their capacity.
#[derive(Default)]
pub struct NonnullFields {
    of_instances: FieldSet,
    of_class: FieldSet,
}

pub fn visit(
    nonnull: &mut NonnullFields,
    class: &ClassContext,
    bugs: &mut BugReporter,
) -> Result<()> {
    nonnull.of_instances.clear();
    nonnull.of_class.clear();
    for field in class.class.fields.iter().filter(|field| !is_synthetic(field)) {
        let is_static = field.access & ACC_STATIC != 0;
        let id = MemberRef {
            class: &class.class.name,
            name: &field.name,
            descriptor: &field.descriptor,
        };
        let id = MemberId::declared(id, is_static);
        if needs_value(class, &FoundField { id: id.clone().into(), access: field.access }) {
            let fields = if is_static { &mut nonnull.of_class } else { &mut nonnull.of_instances };
            fields.insert(id, ());
        }
    }
    for method in class.methods_with_code() {
        let fields = match method.method.name.as_str() {
            "<init>" | "<clinit>" if method.method.access & ACC_STATIC != 0 => &nonnull.of_class,
            "<init>" | "<clinit>" => &nonnull.of_instances,
            _ => continue,
        };
        if !fields.is_empty() {
            check(&method, fields, bugs)?;
        }
    }
    Ok(())
}

/// `checkForInitialization`
fn needs_value(class: &ClassContext, field: &FoundField) -> bool {
    let nullness = class.shared.knowledge().nullness();
    field.is_reference()
        && !field.is_final()
        && nullness.annotation(&Element::Field((*field.id).clone()))
            == Some(NullnessAnnotation::NonNull)
}

fn check(method: &MethodContext, fields: &FieldSet, bugs: &mut BugReporter) -> Result<()> {
    let mut initialized = HashSet::new();
    let mut scan = method.stack_scan();
    let mut delegates = false;
    while let Some(at) = scan.next()? {
        // The rest of the method is only visited for its effects on the stack.
        if delegates {
            continue;
        }
        if at.opcode() == op::INVOKESPECIAL {
            delegates = calls_other_constructor(method, &at, &scan.stack)?;
        } else if let Some(field) = initialized_field(method, &at, &scan.stack, &initialized)? {
            initialized.insert(field);
        }
    }
    if delegates || fields.keys().all(|field| initialized.contains(field)) {
        return Ok(());
    }
    let is_exception = fields.len() > 1 && fields.len() == initialized.len() + 1;
    let priority = if is_exception { HIGH_PRIORITY } else { NORMAL_PRIORITY };
    for field in fields.keys().filter(|field| !initialized.contains(*field)) {
        let mut bug = method.bug("NP_NONNULL_FIELD_NOT_INITIALIZED_IN_CONSTRUCTOR", priority);
        bug.annotations.push(method.class.known_field(field));
        bugs.report(bug);
    }
    Ok(())
}

/// Also for what Kotlin generates to call constructors with default arguments.
fn calls_other_constructor(
    method: &MethodContext,
    at: &At,
    stack: &OpcodeStack,
) -> Result<bool> {
    let called = method.member(&at.instruction)?;
    if method.method.access & ACC_STATIC != 0 || called.name != "<init>" {
        return Ok(false);
    }
    if called.class == method.class.class.name {
        let object = stack.item(argument_count(called.descriptor));
        let object = object.borrow();
        return Ok(object.is_initial_parameter && object.register == 0);
    }
    let last = argument_types(called.descriptor).last();
    Ok(last == Some("Lkotlin/jvm/internal/DefaultConstructorMarker;"))
}

fn initialized_field(
    method: &MethodContext,
    at: &At,
    stack: &OpcodeStack,
    initialized: &HashSet<MemberId>,
) -> Result<Option<MemberId>> {
    let is_static = method.method.access & ACC_STATIC != 0;
    match at.opcode() {
        op::PUTFIELD if !is_static => {
            let object = stack.item(1);
            let object = object.borrow();
            if !object.is_initial_parameter || object.register != 0 {
                return Ok(None);
            }
        }
        op::PUTSTATIC if is_static => {}
        _ => return Ok(None),
    }
    if method.member(&at.instruction)?.class != method.class.class.name {
        return Ok(None);
    }
    let Ok(Some(field)) = at.found_field() else { return Ok(None) };
    if is_static {
        // The value of a field that has none yet does not count.
        let value = stack.item(0);
        let value = value.borrow();
        if value.field().is_some_and(|from| *from == *field.id || !initialized.contains(from)) {
            return Ok(None);
        }
    }
    Ok(needs_value(method.class, &field).then(|| (*field.id).clone()))
}
