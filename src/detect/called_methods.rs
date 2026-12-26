//! Port of `CalledMethods`: which methods of the program are called, and which fields only ever
//! hold empty arrays.

use std::collections::HashSet;
use std::rc::Rc;

use super::context::{ClassContext, ACC_PROTECTED, ACC_PUBLIC};
use super::lambdas::invoked_targets;
use super::method_context::MethodContext;
use crate::analysis::{FoundField, MemberId};
use crate::bugs::BugReporter;
use crate::classfile::instructions::{op, Instruction};
use crate::classfile::reader::Result;
use crate::classfile::MemberRef;

/// Empty if the first pass did not collect calls, as in the original.
#[derive(Default)]
pub struct CalledMethods {
    called: HashSet<Rc<MemberId>>,
    empty_arrays: HashSet<Rc<MemberId>>,
}

#[derive(Default)]
pub struct CallCollector {
    found: CalledMethods,
    non_empty_arrays: HashSet<Rc<MemberId>>,
}

impl CalledMethods {
    /// `XFactory.isCalled`
    pub fn is_called(&self, method: &MemberId) -> bool {
        method.name == "<clinit>" || self.called.contains(method)
    }

    /// `XFactory.isEmptyArrayField`
    pub fn is_empty_array(&self, field: &MemberId) -> bool {
        self.empty_arrays.contains(field)
    }
}

pub fn visit(calls: &mut CallCollector, class: &ClassContext, _: &mut BugReporter) -> Result<()> {
    for method in class.methods_with_code() {
        let mut has_empty_array = false;
        let mut previous = op::NOP;
        for instruction in method.instructions() {
            let instruction = instruction?;
            has_empty_array =
                calls.track_arrays(&method, &instruction, previous, has_empty_array)?;
            previous = instruction.opcode;
            if instruction.is_call() {
                let called = method.member(&instruction)?;
                calls.record_call(class, called, instruction.is_static_call());
            } else if instruction.opcode == op::INVOKEDYNAMIC {
                for (target, is_static) in invoked_targets(class.class, instruction.index()) {
                    calls.record_call(class, target, is_static);
                }
            }
        }
    }
    Ok(())
}

impl CallCollector {
    pub fn finish(mut self) -> CalledMethods {
        self.found.empty_arrays.retain(|field| !self.non_empty_arrays.contains(field));
        self.found
    }

    fn record_call(&mut self, class: &ClassContext, method: MemberRef, is_static: bool) {
        let shared = class.shared;
        if shared.classes.is_app_class(method.class) {
            let method = shared.stack.members.method(&shared.classes, method, is_static);
            self.found.called.insert(method);
        }
    }

    /// Returns whether there is an empty array on top of the stack after the instruction.
    fn track_arrays(
        &mut self,
        method: &MethodContext,
        instruction: &Instruction,
        previous: u8,
        has_empty_array: bool,
    ) -> Result<bool> {
        let is_field_access = matches!(instruction.opcode, op::GETSTATIC..=op::PUTFIELD);
        let field = if is_field_access { method.found_field(instruction)? } else { None };
        Ok(match instruction.opcode {
            op::PUTFIELD | op::PUTSTATIC => {
                let is_hidden = |field: &FoundField| {
                    field.is_final() || field.access & (ACC_PROTECTED | ACC_PUBLIC) == 0
                };
                if let Some(field) = field.filter(is_hidden) {
                    let fields = match has_empty_array {
                        true => &mut self.found.empty_arrays,
                        false => &mut self.non_empty_arrays,
                    };
                    fields.insert(field.id);
                }
                false
            }
            op::GETSTATIC | op::GETFIELD => field.is_some_and(|field| {
                self.found.empty_arrays.contains(&field.id)
                    && !self.non_empty_arrays.contains(&field.id)
                    && field.is_final()
            }),
            _ => creates_empty_array(instruction, previous),
        })
    }
}

pub fn creates_empty_array(instruction: &Instruction, previous: u8) -> bool {
    let is_array = match instruction.opcode {
        op::ANEWARRAY | op::NEWARRAY => true,
        op::MULTIANEWARRAY => instruction.operands[2] == 1,
        _ => false,
    };
    is_array && previous == op::ICONST_0
}
