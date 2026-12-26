//! Port of `FieldItemSummary`, the first-pass detector that finds out what fields contain.

use std::rc::Rc;

use super::context::{ClassContext, Shared, ACC_ABSTRACT, ACC_FINAL, ACC_PRIVATE, ACC_STATIC};
use super::method_context::MethodContext;
use crate::analysis::{has_stubs, MemberId, ProgramPoint};
use crate::bugs::BugReporter;
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::classfile::{Member, MemberRef};
use crate::fast_hash::FastSet;
use crate::stack::{argument_count, At, FieldSummary, Item, OpcodeStack, StackScan};

pub fn visit(_: &mut (), class: &ClassContext, _: &mut BugReporter) -> Result<()> {
    if has_stubs(class.class) {
        return Ok(());
    }
    for method in class.methods_with_code() {
        visit_method(&method)?;
    }
    Ok(())
}

pub fn complete(_: (), shared: &mut Shared) {
    shared.stack.fields.complete(&shared.reflective_classes.borrow());
}

fn visit_method(method: &MethodContext) -> Result<()> {
    let summary = &method.class.shared.stack.fields;
    let class = method.class.class;
    let is_constructor = method.method.name == "<init>";
    let Member { name, descriptor, access, .. } = method.method;
    let id = MemberRef { class: &class.name, name, descriptor };
    let id = MemberId::declared(id, access & ACC_STATIC != 0);
    let mut touched = FastSet::default();
    let mut calls_super = false;
    let mut scan = StackScan::new(method.stack_subject());
    while let Some(at) = scan.next()? {
        let opcode = at.opcode();
        if opcode == op::INVOKEVIRTUAL && is_constructor {
            note_upcalls(method, &id, &at, &scan.stack, summary);
        }
        if opcode == op::INVOKESPECIAL && is_constructor {
            let called = class.constants.member(at.instruction.index())?;
            let is_super_call = called.name == "<init>"
                && called.class != class.name
                && scan.stack.item(argument_count(called.descriptor)).borrow().register == 0;
            let find = || at.found_method().ok().flatten();
            if let Some(called) = is_super_call.then(find).flatten() {
                summary.constructor_calls.borrow_mut().add_super_call(id.clone(), called.id);
            }
            calls_super |= is_super_call;
        }
        if !matches!(opcode, op::PUTFIELD | op::PUTSTATIC) {
            continue;
        }
        let Ok(Some(field)) = at.found_field() else { continue };
        let is_initialization = field.id.class == class.name
            && match opcode {
                op::PUTFIELD => is_constructor && scan.stack.item(1).borrow().register == 0,
                _ => method.method.name == "<clinit>",
            };
        if !is_initialization {
            summary.add_written_outside_constructor(field.id.clone());
        }
        summary.add_value(field.id.clone(), &scan.stack.item(0));
        touched.insert(field.id);
    }
    if calls_super {
        add_defaults(method.class, &touched);
    }
    summary.set_written_by(id, touched);
    Ok(())
}

/// Calls of a constructor that run methods of subclasses.
fn note_upcalls(
    method: &MethodContext,
    constructor: &MemberId,
    at: &At,
    stack: &OpcodeStack,
    summary: &FieldSummary,
) {
    let Ok(Some(called)) = at.found_method() else { return };
    let is_own = stack.item(argument_count(&called.id.descriptor)).borrow().register == 0;
    if !is_own || called.member().access & (ACC_PRIVATE | ACC_FINAL) != 0 {
        return;
    }
    let shared = method.class.shared;
    for target in shared.classes.call_targets(called.id.as_ref(), true, &shared.subtypes) {
        if target.member().access & ACC_ABSTRACT != 0 || target.id == called.id {
            continue;
        }
        // The original leaves out all further targets if a missing class hides the answer.
        let Ok(is_override) =
            shared.classes.is_known_subtype(&target.id.class, &constructor.class)
        else {
            return;
        };
        if is_override {
            let from = ProgramPoint { method: constructor.clone().into(), pc: at.pc() };
            summary.constructor_calls.borrow_mut().add_upcall(from, target.id);
        }
    }
}

/// Fields that a constructor does not write keep their default value.
fn add_defaults(class: &ClassContext, touched: &FastSet<Rc<MemberId>>) {
    let fields = class.class.fields.iter();
    for field in fields.filter(|field| field.access & (ACC_STATIC | ACC_FINAL) == 0) {
        let descriptor = field.descriptor.as_str();
        let member = MemberRef { class: &class.class.name, name: &field.name, descriptor };
        let id = MemberId::declared(member, false);
        if touched.contains(&id) {
            continue;
        }
        let default = match descriptor.as_bytes().first() {
            Some(b'L' | b'[') => Item::null_of(descriptor),
            Some(b'I') => Item::int(0),
            Some(b'J') => Item::long(0),
            _ => Item::new(descriptor),
        };
        class.shared.stack.fields.add_value(id.into(), &default.into_ref());
    }
}
