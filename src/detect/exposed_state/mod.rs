//! Port of `FindReturnRef`: public methods that return a mutable field or store a mutable argument.

mod derived;
mod stored_values;
mod visibility;

use std::rc::Rc;

use super::context::{ClassContext, ACC_PUBLIC, ACC_STATIC};
use super::method_context::MethodContext;
use crate::analysis::MemberId;
use crate::bugs::{BugAccumulator, BugAnnotation, BugReporter, LOW_PRIORITY, NORMAL_PRIORITY};
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::classfile::{Member, MemberRef};
use crate::dataflow::type_of_field;
use crate::stack::{argument_count, At, ItemRef, OpcodeStack};
use derived::{Derivation, Derived, Origin};
use stored_values::StoredValues;
use visibility::{is_own_object, is_own_private, overrides_public};

const ACC_VARARGS: u16 = 0x0080;

#[derive(Default)]
pub struct Exposures {
    derived: Derived,
    stored: StoredValues,
}

pub fn visit(
    exposures: &mut Exposures,
    class: &ClassContext,
    bugs: &mut BugReporter,
) -> Result<()> {
    for method in class.methods_with_code() {
        exposures.stored.collect(&method)?;
    }
    let mut found = BugAccumulator::default();
    for method in class.methods_with_code() {
        let is_checked = method.method.access & ACC_PUBLIC != 0
            && (class.class.access & ACC_PUBLIC != 0 || overrides_public(class, method.method));
        if !is_checked {
            method.run_stack()?;
            continue;
        }
        let mut scan = method.stack_scan();
        while let Some(at) = scan.next()? {
            exposures.check(&method, &at, &scan.stack, &mut found, bugs)?;
            let derived = exposures.derivations(&method, &at, &scan.stack)?;
            scan.finish_instruction();
            if at.opcode() == op::CHECKCAST && scan.stack.is_top() {
                continue;
            }
            for (derivation, origin) in derived {
                exposures.derived.add(scan.stack.item(0), derivation, origin);
            }
        }
    }
    found.report(bugs);
    Ok(())
}

impl Exposures {
    fn check(
        &self,
        method: &MethodContext,
        at: &At,
        stack: &OpcodeStack,
        found: &mut BugAccumulator,
        bugs: &mut BugReporter,
    ) -> Result<()> {
        let is_static = method.method.access & ACC_STATIC != 0;
        let bug = match (at.opcode(), is_static) {
            (op::PUTSTATIC, true) | (op::PUTFIELD, false) => {
                let field = method.member(&at.instruction)?;
                let access = method.found_field(&at.instruction)?.map_or(0, |field| field.access);
                if access & ACC_PUBLIC != 0 || !method.class.is_mutable_type(field.descriptor) {
                    return Ok(());
                }
                let value = stack.item(0);
                let Some(capture) = self.capture(method, &value) else { return Ok(()) };
                if !is_static && !is_own_object(method.class, &stack.item(1))? {
                    return Ok(());
                }
                let is_buffer = matches!(capture, Some(Derivation::Duplicate | Derivation::Wrap));
                let kind = match (is_static, is_buffer) {
                    (true, true) => "EI_EXPOSE_STATIC_BUF2",
                    (true, false) => "EI_EXPOSE_STATIC_REP2",
                    (false, true) => "EI_EXPOSE_BUF2",
                    (false, false) => "EI_EXPOSE_REP2",
                };
                let mut bug = method.bug(kind, priority(capture));
                let field = method.class.referenced_field(field, is_static);
                bug.annotations.push(BugAnnotation::Field(field));
                let register = value.borrow().register;
                let variable = method.local_variable(register, at.pc(), at.pc() - 1);
                bug.annotations.push(BugAnnotation::LocalVariable(variable));
                bug
            }
            (op::ARETURN, _) => {
                let Some((field, derivation)) = self.returned_field(&stack.item(0)) else {
                    return Ok(());
                };
                if !self.is_exposed(method.class, &field) {
                    return Ok(());
                }
                let kind = match (is_static, derivation) {
                    (true, None | Some(Derivation::Clone)) => "MS_EXPOSE_REP",
                    (true, _) => "MS_EXPOSE_BUF",
                    (false, None | Some(Derivation::Clone)) => "EI_EXPOSE_REP",
                    (false, _) => "EI_EXPOSE_BUF",
                };
                let mut bug = method.bug(kind, priority(derivation));
                bug.annotations.push(method.class.known_field(&field));
                bug
            }
            _ => return Ok(()),
        };
        found.add(bug, method.accumulated_line_at(at.instruction.pc), bugs);
        Ok(())
    }

    fn returned_field(&self, value: &ItemRef) -> Option<(MemberId, Option<Derivation>)> {
        if let Some(field) = value.borrow().field() {
            return Some((field.clone(), None));
        }
        Derivation::ALL.into_iter().find_map(|derivation| {
            let field = self.derived.field(value, derivation)?;
            Some((MemberId::clone(field), Some(derivation)))
        })
    }

    fn is_exposed(&self, class: &ClassContext, field: &MemberId) -> bool {
        let shared = class.shared;
        if !is_own_private(class, field)
            || shared.called_methods.is_empty_array(field)
            || field.name.contains("EMPTY")
        {
            return false;
        }
        let members = &shared.stack.members;
        let found = members.field_with_access(&shared.classes, field.as_ref(), field.is_static);
        let kind = type_of_field(&found, shared.knowledge());
        class.is_mutable_type(&kind.descriptor()) && !self.stored.are_immutable(field, class)
    }

    /// `getPotentialCapture`: how the value was made from an argument, if it was.
    fn capture(&self, method: &MethodContext, value: &ItemRef) -> Option<Option<Derivation>> {
        const ORDER: [Derivation; 4] =
            [Derivation::Clone, Derivation::Array, Derivation::Wrap, Derivation::Duplicate];
        let (parameter, derivation) = if value.borrow().is_initial_parameter {
            (value.clone(), None)
        } else {
            ORDER.into_iter().find_map(|derivation| {
                let parameter = self.derived.parameter(value, derivation)?;
                Some((parameter.clone(), Some(derivation)))
            })?
        };
        let Member { access, descriptor, .. } = method.method;
        let count = argument_count(descriptor) + usize::from(access & ACC_STATIC == 0);
        // The original takes the number of the last parameter for its register.
        let is_varargs = access & ACC_VARARGS != 0
            && parameter.borrow().register == count as i32 - 1;
        (!is_varargs).then_some(derivation)
    }

    /// What the instruction will leave on the stack.
    fn derivations(
        &self,
        method: &MethodContext,
        at: &At,
        stack: &OpcodeStack,
    ) -> Result<Vec<(Derivation, Origin)>> {
        let value = stack.item(0);
        let derivation = match at.opcode() {
            op::CHECKCAST => {
                let (derived, clone) = (&self.derived, Derivation::Clone);
                let field = derived.field(&value, clone).cloned().map(Origin::Field);
                let parameter = derived.parameter(&value, clone).cloned().map(Origin::Parameter);
                return Ok(field.into_iter().chain(parameter).map(|o| (clone, o)).collect());
            }
            op::INVOKEVIRTUAL | op::INVOKEINTERFACE | op::INVOKESTATIC => {
                derivation(method.class, at.opcode(), method.member(&at.instruction)?, &value)
            }
            _ => None,
        };
        let Some(derivation) = derivation else { return Ok(Vec::new()) };
        let is_parameter = value.borrow().is_initial_parameter;
        let field = value.borrow().field().filter(|f| is_own_private(method.class, f)).cloned();
        let origin = match field {
            Some(field) => Origin::Field(Rc::new(field)),
            None if is_parameter => Origin::Parameter(value),
            None => return Ok(Vec::new()),
        };
        Ok(vec![(derivation, origin)])
    }
}

fn priority(derivation: Option<Derivation>) -> i32 {
    if derivation.is_some() { LOW_PRIORITY } else { NORMAL_PRIORITY }
}

fn derivation(
    class: &ClassContext,
    opcode: u8,
    called: MemberRef,
    value: &ItemRef,
) -> Option<Derivation> {
    let is_one = |text: &str| text.chars().count() == 1;
    let is_of_buffer = is_buffer(&format!("L{};", called.class));
    match (opcode, called.name) {
        (op::INVOKESTATIC, "wrap") => {
            let (array, buffer) = called.descriptor.strip_prefix("([")?.split_once(')')?;
            (is_of_buffer && is_one(array) && is_buffer(buffer)).then_some(Derivation::Wrap)
        }
        (op::INVOKEVIRTUAL | op::INVOKEINTERFACE, "clone") => {
            let signature = value.borrow().signature.clone();
            let element = signature.strip_prefix('[')?;
            class.is_mutable_type(element).then_some(Derivation::Clone)
        }
        (op::INVOKEVIRTUAL, "duplicate") => {
            let result = called.descriptor.strip_prefix("()")?;
            (is_of_buffer && is_buffer(result)).then_some(Derivation::Duplicate)
        }
        (op::INVOKEVIRTUAL, "array") => {
            let element = called.descriptor.strip_prefix("()[")?;
            (is_of_buffer && is_one(element)).then_some(Derivation::Array)
        }
        _ => None,
    }
}

/// Such as `java.nio.ByteBuffer`, but not `java.nio.Buffer`.
fn is_buffer(descriptor: &str) -> bool {
    let kind = descriptor.strip_prefix("Ljava/nio/").and_then(|rest| rest.strip_suffix("Buffer;"));
    kind.is_some_and(|kind| !kind.is_empty() && kind.chars().all(|c| c.is_ascii_alphabetic()))
}
