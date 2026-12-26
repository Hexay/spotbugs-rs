//! Ports of the searches in `LocalVariableAnnotation` for a parameter that was meant instead of a
//! field.

use std::collections::HashMap;

use super::context::ACC_STATIC;
use super::edit_distance::edit_distance;
use super::method_context::MethodContext;
use crate::bugs::LocalVariableAnnotation;
use crate::classfile::instructions::{op, Instruction, Instructions};
use crate::classfile::reader::Result;
use crate::stack::argument_types;

/// Whether a variable is read before it is written, by program counter. Missing where no path to
/// the end of the method is known.
type Reads = HashMap<usize, bool>;

impl MethodContext<'_> {
    /// `findMatchingIgnoredParameter`
    pub fn ignored_parameter(
        &self,
        field: &str,
        descriptor: &str,
    ) -> Result<Option<LocalVariableAnnotation>> {
        let mut unread = Vec::new();
        for register in self.parameters_of_type(descriptor) {
            if !self.is_read(register)? {
                unread.push(self.suggested_variable(register));
            }
        }
        let first_unnamed = unread.iter().find(|variable| !is_named(variable)).cloned();
        Ok(first_unnamed.or_else(|| most_similar(field, unread).map(|(_, variable)| variable)))
    }

    /// `findUniqueBestMatchingParameter`
    pub fn similar_parameter(
        &self,
        field: &str,
        descriptor: &str,
    ) -> Option<LocalVariableAnnotation> {
        let registers = self.parameters_of_type(descriptor).into_iter();
        let variables = registers.map(|register| self.suggested_variable(register));
        let (distance, best) = most_similar(field, variables.filter(is_named).collect())?;
        (distance < 5).then_some(best)
    }

    /// The original forgets that some parameters take two registers.
    fn parameters_of_type(&self, descriptor: &str) -> Vec<i32> {
        let first = i32::from(self.method.access & ACC_STATIC == 0);
        let parameters = (first..).zip(argument_types(&self.method.descriptor));
        parameters.filter(|(_, d)| *d == descriptor).map(|(register, _)| register).collect()
    }

    fn suggested_variable(&self, register: i32) -> LocalVariableAnnotation {
        self.local_variable(register, 0, 0)
    }

    // TODO: use a port of the control flow graph. The original also drops paths that it finds to be
    // impossible, and exceptions that it finds a handler not to catch.
    fn is_read(&self, register: i32) -> Result<bool> {
        let instructions: Vec<Instruction> =
            Instructions::new(&self.code.bytecode).collect::<Result<_>>()?;
        let mut reads = Reads::new();
        loop {
            let mut has_changed = false;
            for (index, instruction) in instructions.iter().enumerate().rev() {
                let last = index.checked_sub(1).map(|last| instructions[last].opcode);
                if let Some(is_read) = self.reads_from(instruction, last, register, &reads) {
                    has_changed |= reads.insert(instruction.pc, is_read) != Some(is_read);
                }
            }
            if !has_changed {
                return Ok(reads.get(&0) == Some(&true));
            }
        }
    }

    fn reads_from(
        &self,
        instruction: &Instruction,
        last_opcode: Option<u8>,
        register: i32,
        reads: &Reads,
    ) -> Option<bool> {
        let at = |pc: i64| reads.get(&(pc as usize)).copied();
        let opcode = instruction.opcode;
        let is_return = matches!(opcode, op::IRETURN..=op::RETURN);
        let ends = is_return
            || matches!(opcode, op::ATHROW | op::GOTO | op::GOTO_W | op::RET)
            || matches!(opcode, op::TABLESWITCH | op::LOOKUPSWITCH);
        let next = (!ends).then(|| instruction.next_pc() as i64);
        let mut after = is_return.then_some(false);
        for target in next.into_iter().chain(instruction.targets()) {
            after = either(after, at(target));
        }
        let uses_register = instruction.register().map(i32::from) == Some(register);
        let before = after.map(|is_read| match uses_register {
            true if instruction.is_load() || opcode == op::RET => true,
            true if instruction.is_store() => false,
            _ => is_read,
        });
        match self.can_throw(opcode, last_opcode) {
            true => either(before, self.reads_after_exception(instruction.pc, &at)),
            false => before,
        }
    }

    fn reads_after_exception(&self, pc: usize, at: &impl Fn(i64) -> Option<bool>) -> Option<bool> {
        let mut result = None;
        let mut is_caught = false;
        for handler in &self.code.handlers {
            if (usize::from(handler.start_pc)..usize::from(handler.end_pc)).contains(&pc) {
                result = either(result, at(handler.handler_pc.into()));
                let caught = self.class.class.constants.class_name(handler.catch_type);
                is_caught |= handler.catch_type == 0 || caught == Ok("java/lang/Throwable");
            }
        }
        if is_caught { result } else { either(result, Some(false)) }
    }

    /// `BetterCFGBuilder2.isPEI`, which trusts accesses to fields of `this`.
    fn can_throw(&self, opcode: u8, last_opcode: Option<u8>) -> bool {
        let is_static = self.method.access & ACC_STATIC != 0;
        match opcode {
            op::GETFIELD => is_static || last_opcode != Some(op::ALOAD_0),
            op::PUTFIELD => is_static,
            op::IALOAD..=op::SALOAD
            | op::IASTORE..=op::SASTORE
            | op::IDIV
            | op::LDIV
            | op::IREM
            | op::LREM
            | op::INVOKEVIRTUAL..=op::INVOKEDYNAMIC
            | op::NEWARRAY..=op::CHECKCAST
            | op::MONITORENTER
            | op::MULTIANEWARRAY => true,
            _ => false,
        }
    }
}

fn either(a: Option<bool>, b: Option<bool>) -> Option<bool> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a || b),
        _ => a.or(b),
    }
}

fn is_named(variable: &LocalVariableAnnotation) -> bool {
    variable.role == LocalVariableAnnotation::NAMED_ROLE
}

/// The variable with the most similar name and its distance; `None` if two are equally close.
fn most_similar(
    field: &str,
    variables: Vec<LocalVariableAnnotation>,
) -> Option<(usize, LocalVariableAnnotation)> {
    let distance = |variable: &LocalVariableAnnotation| edit_distance(field, &variable.name);
    let shortest = variables.iter().map(distance).min()?;
    let mut closest = variables.into_iter().filter(|variable| distance(variable) == shortest);
    let best = closest.next()?;
    closest.next().is_none().then_some((shortest, best))
}
