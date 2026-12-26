//! Port of `ValueNumberFrameModelingVisitor`.

use std::rc::Rc;

use super::frame::ValueFrame;
use super::loads::Load;
use super::number::{ValueNumber, ValueNumbers};
use crate::analysis::{FoundField, MemberId};
use crate::cfg::{Handle, Instruction, Loadable, MethodCode, Operand};
use crate::classfile::instructions::op;
use crate::analysis::FieldUse;
use crate::dataflow::loaded_fields::{find_field, LoadedFields};
use crate::dataflow::stack_moves::{model_move, pop_words};
use crate::dataflow::{AnalysisError, Knowledge, Result};
use crate::fast_hash::FastMap;
use crate::types::Type;

pub(super) struct Model<'a> {
    pub code: Rc<MethodCode>,
    pub fields: LoadedFields,
    pub knowledge: Knowledge<'a>,
}

#[derive(Default)]
pub(super) struct Constants {
    values: FastMap<Loadable, ValueNumber>,
    strings: FastMap<ValueNumber, Rc<str>>,
}

impl Model<'_> {
    pub fn run(
        &self,
        handle: Handle,
        frame: &mut ValueFrame,
        numbers: &mut ValueNumbers,
        constants: &mut Constants,
    ) -> Result<()> {
        let instruction = self.code.instruction(handle);
        if model_move(&mut frame.frame, instruction)? {
            return Ok(());
        }
        let step = Step { model: self, handle, instruction };
        match (instruction.opcode, &instruction.operand) {
            (op::CHECKCAST, _) => return Ok(()),
            (op::IINC, Operand::Increment { local, amount }) => {
                if *amount != 0 {
                    let local = usize::from(*local);
                    let input = vec![*frame.frame.get(local)];
                    frame.frame.set(local, numbers.outputs(handle, input, 1, 0)[0]);
                }
                return Ok(());
            }
            (op::LDC | op::LDC_W, Operand::Constant { value, .. }) => {
                frame.frame.push(load_constant(value, numbers, constants)?);
                return Ok(());
            }
            (op::GETSTATIC..=op::PUTFIELD, Operand::Member { member, .. }) => {
                if step.access_field(member, frame, numbers)? {
                    return Ok(());
                }
            }
            (op::INVOKESTATIC, Operand::Member { member, .. }) => {
                if names_class_object(member) {
                    let name = frame.frame.peek().ok().and_then(|name| constants.strings.get(name));
                    if let Some(name) = name {
                        frame.frame.pop()?;
                        frame.frame.push(numbers.class_object(name));
                        return Ok(());
                    }
                } else if step.use_loaded_field(!member.descriptor.ends_with(")V"), frame, numbers)? {
                    return Ok(());
                }
            }
            (op::INVOKEVIRTUAL, Operand::Member { member, .. }) if is_class_cast(member) => {
                let value = frame.frame.pop()?;
                frame.frame.pop()?;
                frame.frame.push(value);
                return Ok(());
            }
            (op::MONITORENTER, _) => {
                let locked = frame.frame.stack_value(0).ok().copied();
                frame.forget_all_except_of(locked);
            }
            _ => {}
        }
        step.model_normally(frame, numbers)
    }

    /// `visitInvokeOnException`: what a call forgets even if it fails.
    pub fn run_failed_call(&self, handle: Handle, frame: &mut ValueFrame) {
        let summary = self.knowledge.fields;
        let instruction = self.code.instruction(handle);
        if frame.loads.is_empty() {
            return;
        }
        let Some(called) = instruction.member() else {
            self.forget_arguments(instruction, frame);
            return;
        };
        let is_dynamic = matches!(instruction.opcode, op::INVOKEINTERFACE | op::INVOKEVIRTUAL);
        if is_dynamic && called.name.to_lowercase().contains("lock") {
            frame.forget_all(false, summary);
            return;
        }
        if instruction.opcode == op::INVOKEVIRTUAL && is_class_cast(called) {
            return;
        }
        let is_static = instruction.opcode == op::INVOKESTATIC;
        let is_access = called.name.starts_with("access$") && self.fields.get(handle).is_some();
        if is_static && (names_class_object(called) || is_access) {
            return;
        }
        self.forget_after_call(instruction, called, frame);
        if is_static {
            frame.forget_all_of(None, summary);
        }
    }

    fn forget_after_call(&self, call: &Instruction, called: &MemberId, frame: &mut ValueFrame) {
        let Knowledge { classes, fields: summary, effects, .. } = self.knowledge;
        let is_known = !classes.is_broken(&called.class);
        let found = || classes.find_declared_method(called.as_ref(), called.is_static);
        if let Some(found) = is_known.then(found).flatten() {
            if effects.keeps_fields(&found.id) {
                return;
            }
            if let Some(written) = summary.written_by(&found.id) {
                frame.forget_fields(&written);
            }
        }
        frame.forget_with_similar_name(&called.class, &called.name);
        if self.forget_arguments(call, frame) {
            frame.forget_all(true, summary);
        }
    }

    fn forget_arguments(&self, call: &Instruction, frame: &mut ValueFrame) -> bool {
        // TODO: the original logs an error if the stack is too small.
        let Ok(arguments) = frame.frame.top_words(call.consumed()) else { return false };
        for argument in arguments.to_vec() {
            frame.forget_all_of(Some(argument), self.knowledge.fields);
        }
        true
    }
}

struct Step<'a> {
    model: &'a Model<'a>,
    handle: Handle,
    instruction: &'a Instruction,
}

impl Step<'_> {
    fn model_normally(&self, frame: &mut ValueFrame, numbers: &mut ValueNumbers) -> Result<()> {
        let flags = match self.instruction.opcode {
            op::ACONST_NULL..=op::SIPUSH => ValueNumber::CONSTANT_VALUE,
            op::IALOAD..=op::SALOAD | op::IASTORE..=op::SASTORE => ValueNumber::ARRAY_VALUE,
            _ if self.instruction.is_call() => ValueNumber::RETURN_VALUE,
            _ => 0,
        };
        let inputs = pop_words(&mut frame.frame, self.instruction.consumed())?;
        self.push(self.outputs(inputs, flags, numbers), frame);
        Ok(())
    }

    fn outputs(
        &self,
        inputs: Vec<ValueNumber>,
        flags: i32,
        numbers: &mut ValueNumbers,
    ) -> Vec<ValueNumber> {
        numbers.outputs(self.handle, inputs, self.instruction.produced(), flags)
    }

    fn push(&self, values: Vec<ValueNumber>, frame: &mut ValueFrame) {
        values.into_iter().for_each(|value| frame.frame.push(value));
    }

    /// The result is false if the instruction must be modelled like any other.
    fn access_field(
        &self,
        member: &MemberId,
        frame: &mut ValueFrame,
        numbers: &mut ValueNumbers,
    ) -> Result<bool> {
        let opcode = self.instruction.opcode;
        if opcode == op::GETSTATIC && member.descriptor == "Ljava/lang/Class;" {
            if let Some(name) = member.name.strip_prefix("class$") {
                frame.frame.push(numbers.class_object(&name.replace('$', ".")));
                return Ok(true);
            }
        }
        if matches!(opcode, op::GETSTATIC | op::GETFIELD) {
            let field = find_field(member, self.model.knowledge);
            if field.is_some_and(|field| field.is_volatile()) {
                frame.forget_all(false, self.model.knowledge.fields);
            }
        }
        self.use_loaded_field(false, frame, numbers)
    }

    /// Uses what is known about the values of fields. `long` and `double` ones are left out.
    fn use_loaded_field(
        &self,
        pushes_stored: bool,
        frame: &mut ValueFrame,
        numbers: &mut ValueNumbers,
    ) -> Result<bool> {
        let fields = &self.model.fields;
        let Some(FieldUse { field, is_load }) = fields.get(self.handle) else { return Ok(false) };
        if matches!(field.id.descriptor.as_str(), "D" | "J") {
            return Ok(false);
        }
        if *is_load {
            self.load(field, frame, numbers)?;
        } else if fields.is_loaded(field) {
            self.store(field, pushes_stored, frame)?;
        } else {
            return Ok(false);
        }
        Ok(true)
    }

    fn load(
        &self,
        field: &Rc<FoundField>,
        frame: &mut ValueFrame,
        numbers: &mut ValueNumbers,
    ) -> Result<()> {
        let reference = if field.id.is_static { None } else { Some(frame.frame.pop()?) };
        let load = Load { reference, field: field.clone() };
        let known = frame.loads.get(&load).cloned();
        let value = known.unwrap_or_else(|| {
            let value = self.outputs(reference.into_iter().collect(), 0, numbers);
            frame.add_load(load, value.clone());
            value
        });
        self.push(value, frame);
        Ok(())
    }

    fn store(
        &self,
        field: &Rc<FoundField>,
        pushes_stored: bool,
        frame: &mut ValueFrame,
    ) -> Result<()> {
        let mut stored = pop_words(&mut frame.frame, self.instruction.consumed())?;
        let reference = (!field.id.is_static).then(|| stored.remove(0));
        if pushes_stored {
            self.push(stored.clone(), frame);
        }
        // The same field of another object might be that of the same object.
        frame.forget_field(field);
        frame.add_load(Load { reference, field: field.clone() }, stored);
        Ok(())
    }
}

fn load_constant(
    constant: &Loadable,
    numbers: &mut ValueNumbers,
    constants: &mut Constants,
) -> Result<ValueNumber> {
    if let Loadable::Class(name) = constant {
        if let Some(name) = Type::of_constant(name).class_name() {
            return Ok(numbers.class_object(name));
        }
    }
    if *constant == Loadable::Unsupported {
        return Err(AnalysisError::Failed("Unknown or invalid constant type".to_owned()));
    }
    if let Some(known) = constants.values.get(constant) {
        return Ok(*known);
    }
    let value = numbers.fresh(ValueNumber::CONSTANT_VALUE);
    constants.values.insert(constant.clone(), value);
    if let Loadable::String(text) = constant {
        constants.strings.insert(value, text.clone());
    }
    Ok(value)
}

/// `Class.forName`, or what old compilers use in its place.
fn names_class_object(called: &MemberId) -> bool {
    (called.name == "forName" && called.class == "java/lang/Class" || called.name == "class$")
        && called.descriptor == "(Ljava/lang/String;)Ljava/lang/Class;"
}

fn is_class_cast(called: &MemberId) -> bool {
    called.name == "cast" && called.class == "java/lang/Class"
}
