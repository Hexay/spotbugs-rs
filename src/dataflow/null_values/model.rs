//! Port of `IsNullValueFrameModelingVisitor`: what instructions do to values that may be null.

use super::assertions::{is_assertion, is_severe_level};
use super::calls::{required_arguments, returned};
use super::frame::NullFrame;
use super::value::NullValue;
use super::NullValues;
use crate::analysis::MemberId;
use crate::cfg::{Instruction, Location};
use crate::classfile::instructions::op;
use crate::dataflow::stack_moves::{model_move, model_plainly, pop_words};
use crate::dataflow::value_numbers::Load;
use crate::dataflow::{Knowledge, Result, ValueNumber};
use crate::nullness::{Element, NullnessAnnotation};

impl NullValues<'_> {
    /// The result is the slot that null was put into, if any.
    pub(super) fn run(&self, at: Location, fact: &mut NullFrame) -> Result<Option<usize>> {
        let instruction = self.cfg.code.instruction(at.handle);
        let new_null = match instruction.opcode {
            op::ACONST_NULL => self.produce(at, fact, NullValue::NULL),
            op::NEW | op::LDC | op::LDC_W => self.produce(at, fact, NullValue::NON_NULL),
            op::LDC2_W => {
                fact.frame.push(NullValue::NON_NULL);
                fact.frame.push(NullValue::NON_NULL);
                None
            }
            op::NEWARRAY | op::ANEWARRAY | op::MULTIANEWARRAY => {
                self.replace(at, instruction, fact, NullValue::NON_NULL)?
            }
            op::CHECKCAST => None,
            op::GETFIELD | op::GETSTATIC if instruction.produced() == 1 => {
                self.run_load(at, instruction, fact)?
            }
            op::PUTFIELD if instruction.consumed() == 2 => {
                self.run_store(at, instruction, fact)?;
                None
            }
            op::INVOKEVIRTUAL..=op::INVOKEINTERFACE => self.run_call(at, instruction, fact)?,
            _ => {
                if !model_move(&mut fact.frame, instruction)? {
                    model_plainly(&mut fact.frame, instruction, &NullValue::UNKNOWN)?;
                }
                None
            }
        };
        if fact.frame.is_valid() && is_assertion(self.class, &self.cfg.code, at.handle) {
            let forget = |value: NullValue| match value.might_be_null() {
                true => NullValue::UNKNOWN,
                false => value,
            };
            fact.change_all(forget);
        }
        Ok(new_null)
    }

    fn produce(&self, at: Location, fact: &mut NullFrame, value: NullValue) -> Option<usize> {
        fact.frame.push(value);
        self.note_top_value(at, fact)
    }

    /// Pushes a value in the place of all that the instruction pops.
    fn replace(
        &self,
        at: Location,
        instruction: &Instruction,
        fact: &mut NullFrame,
        value: NullValue,
    ) -> Result<Option<usize>> {
        pop_words(&mut fact.frame, instruction.consumed())?;
        Ok(self.produce(at, fact, value))
    }

    /// `newValueOnTOS`
    fn note_top_value(&self, at: Location, fact: &mut NullFrame) -> Option<usize> {
        let value = *fact.frame.peek().ok()?;
        if let Some(number) = self.number_after(at) {
            fact.set_known(number, value);
        }
        value.is_null().then(|| fact.frame.slot_count() - 1)
    }

    /// The number of the topmost value after an instruction.
    // TODO: log errors.
    fn number_after(&self, at: Location) -> Option<ValueNumber> {
        let after = self.numbers.after(at).ok().filter(|_| self.tracks_values)?;
        after.frame.peek().ok().copied()
    }

    fn run_load(
        &self,
        at: Location,
        instruction: &Instruction,
        fact: &mut NullFrame,
    ) -> Result<Option<usize>> {
        if let Some(known) = self.number_after(at).and_then(|number| fact.known_value(number)) {
            return self.replace(at, instruction, fact, known);
        }
        let Some(member) = instruction.member() else { return Ok(None) };
        let Knowledge { classes, members, fields, .. } = self.knowledge;
        let is_static = instruction.opcode == op::GETSTATIC;
        let field = members.field_with_access(classes, MemberId::as_ref(member), is_static);
        if is_static {
            if field.is_final() && fields.value(&field).is_null {
                return Ok(self.produce(at, fact, NullValue::NULL));
            }
            if is_severe_level(&field.id.class, &field.id.name) {
                fact.move_to_exception_path();
            }
            if field.id.name.starts_with("class$") {
                return Ok(self.produce(at, fact, NullValue::NON_NULL));
            }
        }
        let value = match self.knowledge.nullness().annotation(&Element::Field((*field.id).clone()))
        {
            Some(NullnessAnnotation::NonNull) => NullValue::NON_NULL,
            Some(NullnessAnnotation::CheckForNull) => {
                NullValue::NULL_ON_SOME_PATH.with_flags(NullValue::FIELD)
            }
            _ => {
                model_plainly(&mut fact.frame, instruction, &NullValue::UNKNOWN)?;
                return Ok(None);
            }
        };
        self.replace(at, instruction, fact, value)
    }

    fn run_store(
        &self,
        at: Location,
        instruction: &Instruction,
        fact: &mut NullFrame,
    ) -> Result<()> {
        let stored = fact.frame.peek().copied();
        model_plainly(&mut fact.frame, instruction, &NullValue::UNKNOWN)?;
        let Some((stored, member)) = stored.ok().zip(instruction.member()) else { return Ok(()) };
        let Knowledge { classes, members, .. } = self.knowledge;
        let field = members.field_with_access(classes, MemberId::as_ref(member), false);
        // TODO: log errors.
        let Ok(before) = self.numbers.at(at) else { return Ok(()) };
        let Ok(reference) = before.frame.stack_value(1).copied() else { return Ok(()) };
        let load = Load { reference: Some(reference), field: field.into() };
        let Ok(after) = self.numbers.after(at) else { return Ok(()) };
        for number in after.loads.get(&load).into_iter().flatten() {
            fact.set_known(*number, stored);
        }
        Ok(())
    }

    fn run_call(
        &self,
        at: Location,
        call: &Instruction,
        fact: &mut NullFrame,
    ) -> Result<Option<usize>> {
        if self.tracks_values {
            // TODO: log the error.
            let _ = self.use_arguments(at, call, fact);
            if !fact.frame.is_valid() {
                return Ok(None);
            }
        }
        match returned(at, call, &self.types, self.knowledge) {
            Some(value) => {
                model_plainly(&mut fact.frame, call, &value)?;
                Ok(self.note_top_value(at, fact))
            }
            None => {
                model_plainly(&mut fact.frame, call, &NullValue::UNKNOWN)?;
                Ok(None)
            }
        }
    }

    /// Arguments that must not be null are not null after the call, or there is no after.
    fn use_arguments(&self, at: Location, call: &Instruction, fact: &mut NullFrame) -> Result<()> {
        let numbers = self.numbers.at(at)?;
        let used = NullValue::used_at(at);
        for number in required_arguments(at, call, &numbers, &self.types, self.knowledge)?.keys() {
            let known = fact.known_value(*number).filter(|known| !known.is_non_null());
            if let Some(known) = known {
                if known.is_null() {
                    fact.set_top();
                    return Ok(());
                }
                fact.set_known(*number, used);
            }
            for (slot, same) in numbers.frame.slots().iter().enumerate() {
                let value = *fact.frame.get(slot);
                if same == number && !value.is_non_null() {
                    fact.frame.set(slot, used);
                    if value.is_null() {
                        fact.set_top();
                        return Ok(());
                    }
                }
            }
        }
        Ok(())
    }
}
