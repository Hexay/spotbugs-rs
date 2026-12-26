//! What the original finds with `OpcodeStackScanner` at the instructions in the control flow graph.

use std::rc::Rc;

use crate::analysis::{FoundField, MemberId};
use crate::classfile::instructions::op;
use crate::detect::context::Shared;
use crate::detect::method_context::MethodContext;
use crate::stack::{At, Item, OpcodeStack};

pub struct Reachable {
    pub opcode: u8,
    /// For a store, the field if it can be found.
    pub field: Option<Rc<MemberId>>,
    /// `None` if the stack is empty.
    pub top: Option<Item>,
    /// The fields that the topmost values were loaded from before the call that comes right before
    /// the instruction, in the same block.
    pub before_call: Vec<Option<Rc<MemberId>>>,
}

struct Place {
    pc: i32,
    opcode: u8,
    call_pc: Option<i32>,
}

pub fn find(method: &MethodContext, opcodes: &[u8]) -> Vec<Reachable> {
    if !method.has_opcode(opcodes) {
        method.check_cfg();
        return Vec::new();
    }
    let places = places(method, opcodes);
    if places.is_empty() {
        return Vec::new();
    }
    let mut found: Vec<Reachable> = places
        .iter()
        .map(|place| Reachable {
            opcode: place.opcode,
            field: None,
            top: None,
            before_call: Vec::new(),
        })
        .collect();
    let mut scan = method.stack_scan();
    while let Ok(Some(at)) = scan.next() {
        for (place, reachable) in places.iter().zip(&mut found) {
            if place.pc == at.pc() {
                let top = || scan.stack.item(0).borrow().clone();
                reachable.top = (scan.stack.depth() > 0).then(top);
                reachable.field = stored_field(&at);
            } else if place.call_pc == Some(at.pc()) {
                reachable.before_call = loaded_fields(&scan.stack);
            }
        }
    }
    found
}

/// In the order of the bytecode.
fn places(method: &MethodContext, opcodes: &[u8]) -> Vec<Place> {
    let Ok(analyses) = method.analyses() else { return Vec::new() };
    let cfg = &analyses.cfg;
    let code = &cfg.code;
    let mut locations: Vec<_> = cfg
        .locations()
        .filter(|at| opcodes.contains(&code.instruction(at.handle).opcode))
        .collect();
    locations.sort_by_key(|at| code.position(at.handle));
    let places = locations.into_iter().map(|at| {
        let previous = at.handle.checked_sub(1).filter(|h| cfg.block(at.block).contains(*h));
        let is_call = |opcode| matches!(opcode, op::INVOKEVIRTUAL..=op::INVOKEINTERFACE);
        let call = previous.filter(|handle| is_call(code.instruction(*handle).opcode));
        Place {
            pc: code.position(at.handle),
            opcode: code.instruction(at.handle).opcode,
            call_pc: call.map(|handle| code.position(handle)),
        }
    });
    places.collect()
}

/// `Hierarchy.findXField`
fn stored_field(at: &At) -> Option<Rc<MemberId>> {
    let is_store = matches!(at.opcode(), op::PUTFIELD | op::PUTSTATIC);
    let field = is_store.then(|| at.field().ok()).flatten()?;
    field.is_resolved.then_some(field)
}

fn loaded_fields(stack: &OpcodeStack) -> Vec<Option<Rc<MemberId>>> {
    let field = |offset| stack.item(offset).borrow().field().cloned().map(Rc::new);
    (0..stack.depth().min(3)).map(field).collect()
}

/// The field with its modifiers.
pub fn with_access(shared: &Shared, field: &MemberId) -> FoundField {
    shared.stack.members.field_with_access(&shared.classes, field.as_ref(), field.is_static)
}
