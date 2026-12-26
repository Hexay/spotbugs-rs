//! Port of `FindPublicAttributes`: public fields that the methods of the class modify.

use std::collections::{HashMap, HashSet};

use super::context::{ClassContext, ACC_ENUM, ACC_PUBLIC};
use super::method_context::MethodContext;
use super::mutable_classes::{has_setter_name, is_constructor_like};
use crate::analysis::MemberId;
use crate::bugs::{BugAnnotation, BugReporter, SourceLine, LOW_PRIORITY, NORMAL_PRIORITY};
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::stack::{argument_count, At, OpcodeStack};

/// The original keeps this between classes.
#[derive(Default)]
pub struct KnownFields {
    reported: HashSet<MemberId>,
    /// Constructors and static initializers come first.
    first_access: HashMap<MemberId, SourceLine>,
}

struct Change {
    field: MemberId,
    kind: &'static str,
    priority: i32,
}

pub fn visit(known: &mut KnownFields, class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    let is_initializer = |method: &MethodContext| method.method.name.starts_with('<');
    for method in class.methods_with_code().filter(is_initializer) {
        let mut scan = method.stack_scan();
        while let Some(at) = scan.next_instruction()? {
            known.note_access(&method, &at);
        }
    }
    let is_simple_class = class.class.access & ACC_ENUM == 0 && !class.class.name.contains('$');
    for method in class.methods_with_code() {
        let reports = is_simple_class && !is_constructor_like(&method.method.name);
        let mut scan = method.stack_scan();
        while let Some(at) = scan.next_instruction()? {
            known.note_access(&method, &at);
            if !reports || scan.stack.is_top() {
                continue;
            }
            let Some(change) = find_change(class, &at, &scan.stack) else { continue };
            if known.reported.contains(&change.field) || !is_own_public_field(class, &change.field) {
                continue;
            }
            let line = known.first_access.get(&change.field).cloned();
            let line = line.unwrap_or_else(|| method.source_line_at(at.instruction.pc));
            let mut bug = class.bug(change.kind, change.priority);
            bug.annotations.push(class.known_field(&change.field));
            bug.annotations.push(BugAnnotation::SourceLine(line));
            bugs.report(bug);
            known.reported.insert(change.field);
        }
    }
    Ok(())
}

impl KnownFields {
    fn note_access(&mut self, method: &MethodContext, at: &At) {
        if !matches!(at.opcode(), op::GETSTATIC..=op::PUTFIELD) {
            return;
        }
        if let Some(field) = at.found_field().ok().flatten() {
            let line = || method.source_line_at(at.instruction.pc);
            self.first_access.entry((*field.id).clone()).or_insert_with(line);
        }
    }
}

fn find_change(class: &ClassContext, at: &At, stack: &OpcodeStack) -> Option<Change> {
    match at.opcode() {
        op::PUTFIELD | op::PUTSTATIC => Some(Change {
            field: (*at.found_field().ok()??.id).clone(),
            kind: "PA_PUBLIC_PRIMITIVE_ATTRIBUTE",
            priority: NORMAL_PRIORITY,
        }),
        op::AASTORE => Some(Change {
            field: stack.item(2).borrow().field()?.clone(),
            kind: "PA_PUBLIC_ARRAY_ATTRIBUTE",
            priority: NORMAL_PRIORITY,
        }),
        op::INVOKEINTERFACE | op::INVOKEVIRTUAL => {
            let called = at.found_method().ok()??;
            if !has_setter_name(&called.id.name) {
                return None;
            }
            let receiver = stack.item(argument_count(&called.id.descriptor));
            let field = receiver.borrow().field()?.clone();
            let is_candidate = !field.is_static
                && is_own_public_field(class, &field)
                && class.is_mutable_type(&field.descriptor);
            is_candidate.then_some(Change {
                field,
                kind: "PA_PUBLIC_MUTABLE_OBJECT_ATTRIBUTE",
                priority: LOW_PRIORITY,
            })
        }
        _ => None,
    }
}

fn is_own_public_field(class: &ClassContext, field: &MemberId) -> bool {
    let is_public = |id: &MemberId| {
        id.find_in(&class.class.fields).is_some_and(|field| field.access & ACC_PUBLIC != 0)
    };
    field.is_resolved && field.class == class.class.name && is_public(field)
}
