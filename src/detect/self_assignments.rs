//! Port of `FindFieldSelfAssignment`: assigning a field to itself or a variable twice.

use std::rc::Rc;

use super::context::ClassContext;
use super::method_context::MethodContext;
use crate::analysis::MemberId;
use crate::bugs::{
    BugAnnotation, BugInstance, BugReporter, LocalVariableAnnotation, HIGH_PRIORITY,
    NORMAL_PRIORITY,
};
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::stack::{At, Item, ItemRef, OpcodeStack};

/// Progress through `dup; store; store`.
#[derive(PartialEq)]
enum DoubleStore {
    None,
    Duplicated,
    Stored,
}

struct Search {
    last_call: i32,
    /// Chained assignments copied this field, and the next one may write it back.
    copied: Option<Rc<MemberId>>,
    /// Fields of an outer instance with the register that the inner instance was in. The original
    /// attaches the register to the stack item.
    outer_fields: Vec<(ItemRef, i32)>,
}

/// The original keeps the register of the last duplicated value between methods and classes.
pub fn visit(register: &mut i32, class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    for method in class.methods_with_code() {
        let mut search = Search { last_call: -1, copied: None, outer_fields: Vec::new() };
        let mut stage = DoubleStore::None;
        let mut scan = method.stack_scan();
        while let Some(at) = scan.next()? {
            if at.opcode() == op::PUTFIELD {
                search.check_assignment(&method, &at, &scan.stack, *register, bugs)?;
            } else {
                search.copied = None;
            }
            if matches!(at.opcode(), op::INVOKEVIRTUAL..=op::INVOKEINTERFACE) {
                search.last_call = at.pc();
            }

            let stored = at.instruction.register().filter(|_| at.instruction.is_store());
            let stored = stored.map(i32::from);
            stage = match (stage, stored) {
                (DoubleStore::None, _) if at.opcode() == op::DUP => DoubleStore::Duplicated,
                (DoubleStore::Duplicated, Some(stored)) => {
                    *register = stored;
                    DoubleStore::Stored
                }
                (DoubleStore::Stored, Some(stored)) if stored == *register => {
                    report_double_store(&method, &at, stored, bugs);
                    DoubleStore::None
                }
                _ => DoubleStore::None,
            };

            if let Some(inner) = outer_instance_source(&at, &scan.stack) {
                scan.finish_instruction();
                search.outer_fields.push((scan.stack.item(0), inner));
            }
        }
    }
    Ok(())
}

fn report_double_store(method: &MethodContext, at: &At, register: i32, bugs: &mut BugReporter) {
    let mut bug = method.bug("SA_LOCAL_DOUBLE_ASSIGNMENT", NORMAL_PRIORITY);
    let variable = method.local_variable(register, at.pc(), at.pc() - 1);
    let line = method.source_line_at(at.instruction.pc);
    bug.annotations.push(BugAnnotation::LocalVariable(variable));
    bug.annotations.push(BugAnnotation::SourceLine(line));
    bugs.report(bug);
}

/// The register from which `this$0` was loaded if the instruction reads one of its fields.
fn outer_instance_source(at: &At, stack: &OpcodeStack) -> Option<i32> {
    if at.opcode() != op::GETFIELD {
        return None;
    }
    at.found_field().ok()??;
    let object = stack.item(0);
    let object = object.borrow();
    let is_outer = object.field().is_some_and(|field| field.name == "this$0");
    Some(object.field_loaded_from_register).filter(|register| is_outer && *register > -1)
}

impl Search {
    fn check_assignment(
        &mut self,
        method: &MethodContext,
        at: &At,
        stack: &OpcodeStack,
        last_register: i32,
        bugs: &mut BugReporter,
    ) -> Result<()> {
        let Some(field) = at.found_field().ok().flatten().map(|field| field.id) else {
            self.copied = None;
            return Ok(());
        };
        if self.copied.take().as_ref() == Some(&field) {
            bugs.report(describe(method, at, HIGH_PRIORITY, None)?);
        }
        let (value, object) = (stack.item(0), stack.item(1));
        let next_opcode = method.code.bytecode.get(at.instruction.next_pc());
        if stack.depth() >= 4
            && next_opcode == Some(&op::PUTFIELD)
            && self.copies_back(&field, stack)
        {
            self.copied = Some(field.clone());
        }
        let register = object.borrow().register;
        let value = value.borrow();
        if value.field() != Some(&*field)
            || register < 0
            || register != value.field_loaded_from_register
            || !self.is_recent(&value)
        {
            return Ok(());
        }
        let name = &field.name;
        let descriptor = &field.descriptor;
        let ignored = method.ignored_parameter(name, descriptor)?;
        let mut priority = NORMAL_PRIORITY - i32::from(ignored.is_some());
        let intended = ignored.or_else(|| method.similar_parameter(name, descriptor));
        if intended.is_none() {
            let signature = |register| stack.local(register).borrow().signature.clone();
            // The original compares with the object itself, too.
            let has_other = (0..stack.local_count())
                .any(|other| other != last_register && signature(other) == signature(register));
            priority -= i32::from(has_other);
        }
        bugs.report(describe(method, at, priority, intended)?);
        Ok(())
    }

    /// Whether the value below is the same field of the same object, to be assigned next.
    fn copies_back(&self, field: &MemberId, stack: &OpcodeStack) -> bool {
        let (copied, target) = (stack.item(2), stack.item(3));
        let outer = self.outer_fields.iter().rev().find(|(item, _)| Rc::ptr_eq(item, &copied));
        let (copied, target) = (copied.borrow(), target.borrow());
        let is_same_object = target.register >= 0
            && target.register == copied.field_loaded_from_register
            || target.field_loaded_from_register >= 0
                && outer.is_some_and(|(_, inner)| target.field_loaded_from_register == *inner);
        copied.field() == Some(field)
            && is_same_object
            && !copied.is_same_value(&stack.item(0).borrow())
            && self.is_recent(&copied)
    }

    fn is_recent(&self, value: &Item) -> bool {
        value.pc == -1 || value.pc > self.last_call
    }
}

fn describe(
    method: &MethodContext,
    at: &At,
    priority: i32,
    intended: Option<LocalVariableAnnotation>,
) -> Result<BugInstance> {
    let mut bug = method.bug("SA_FIELD_SELF_ASSIGNMENT", priority);
    let field = method.class.class.constants.member(at.instruction.index())?;
    let field = method.class.referenced_field(field, false);
    bug.annotations.push(BugAnnotation::Field(field));
    let role = LocalVariableAnnotation::DID_YOU_MEAN_ROLE;
    let intended = intended.map(|variable| LocalVariableAnnotation { role, ..variable });
    bug.annotations.extend(intended.map(BugAnnotation::LocalVariable));
    let line = method.source_line_at(at.instruction.pc);
    bug.annotations.push(BugAnnotation::SourceLine(line));
    Ok(bug)
}
