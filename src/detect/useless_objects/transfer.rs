//! What each instruction does with the new objects of a method.

use super::values::{Objects, Values};
use super::{Place, Subject};
use crate::analysis::{MemberId, MethodEffect};
use crate::cfg::{Handle, Instruction, NONNULL2Z, NULL2Z};
use crate::classfile::instructions::op;
use crate::classfile::MemberRef;
use crate::dataflow::{Result, ValueNumber};

impl Subject<'_> {
    fn handle(&self, place: Place) -> Option<Handle> {
        match place {
            Place::At(at) => Some(at.handle),
            Place::Thrower(block) => self.analyses.cfg.block(block).thrower,
        }
    }

    /// Whether anything new became known.
    pub fn transfer(&self, place: Place, values: &mut Values) -> Result<bool> {
        let code = &self.analyses.cfg.code;
        let before = self.values_before(place)?.frame;
        let Some(handle) = self.handle(place).filter(|_| before.is_valid()) else {
            return Ok(false);
        };
        let instruction = code.instruction(handle);
        if let (op::IINC, Some(local)) = (instruction.opcode, instruction.local()) {
            let local = usize::from(local);
            let Some(objects) = values.live(*before.get(local)) else { return Ok(false) };
            let after = self.values_after(place)?.frame;
            return Ok(values.propagate(&objects, None, *after.get(local)));
        }
        let words = before.top_words(instruction.consumed())?;
        let mut has_changed = false;
        for index in 0..words.len() {
            if let Some(objects) = values.live(words[index]) {
                let used = Used { instruction, handle, words, index, objects };
                has_changed |= self.transfer_word(place, &used, values)?;
            }
        }
        Ok(has_changed)
    }

    fn transfer_word(&self, place: Place, used: &Used, values: &mut Values) -> Result<bool> {
        let Used { instruction, words, index, objects, .. } = used;
        let value = used.value();
        Ok(match instruction.opcode {
            op::ASTORE | op::ASTORE_0..=op::ASTORE_3 => self.store(used, values),
            op::POP..=op::DUP_X1
            | op::DUP2
            | op::DUP2_X1
            | op::SWAP
            | op::ISTORE..=op::DSTORE
            | op::ISTORE_0..=op::DSTORE_3
            | op::CHECKCAST
            | op::MONITORENTER
            | NULL2Z
            | NONNULL2Z => false,
            op::IADD..=op::LXOR | op::I2L..=op::DCMPG | op::ARRAYLENGTH => {
                let result = *self.values_after(place)?.frame.peek()?;
                values.propagate(objects, None, result)
            }
            // The original forgets `faload` and `fastore`.
            op::GETFIELD
            | op::IALOAD
            | op::LALOAD
            | op::DALOAD..=op::SALOAD => {
                let result = *self.values_after(place)?.frame.peek()?;
                values.propagate(objects, Some(value), result)
            }
            op::PUTFIELD | op::IASTORE | op::LASTORE | op::DASTORE..=op::SASTORE => {
                if *index > 0 {
                    return Ok(match values.has_escaped(words[0]) {
                        true => values.escape(objects),
                        false => values.propagate(objects, None, words[0]),
                    });
                }
                let stored = words[words.len() - 1];
                let is_known = stored.has_flag(ValueNumber::CONSTANT_VALUE)
                    || stored.has_flag(ValueNumber::CLASS_OBJECT)
                    || values.is_observed(stored);
                let has_changed = !is_known && values.escape_derived(objects, value);
                values.change_object_only(objects, value) || has_changed
            }
            op::INVOKEVIRTUAL..=op::INVOKEINTERFACE => self.call(place, used, values)?,
            _ => values.escape(objects),
        })
    }

    fn store(&self, used: &Used, values: &mut Values) -> bool {
        let code = &self.analyses.cfg.code;
        let number = used.value().number;
        let local = used.instruction.local().map_or(0, i32::from);
        let pc = code.next(used.handle).map_or(0, |next| code.position(next));
        values.change(&used.objects, |info| {
            if info.variable.is_some() || info.number != number {
                return false;
            }
            let name = self.method.variable_name(local, pc);
            info.variable = Some(name.map_or_else(|| format!("var${local}"), str::to_owned));
            info.has_object_only_call = false;
            true
        })
    }

    fn call(&self, place: Place, used: &Used, values: &mut Values) -> Result<bool> {
        let Used { instruction, words, index, objects, .. } = used;
        let Some(named) = instruction.member() else { return Ok(false) };
        let called = self.known_receiver(place, words.len() - 1, named);
        let effects = &self.method.class.shared.effects;
        Ok(match effects.of(called.as_ref().unwrap_or(named)) {
            MethodEffect::None | MethodEffect::InitializesClass if named.name == "<init>" => {
                match self.analyses.value_numbers()?.analysis.is_this(words[0]) {
                    true => values.escape(objects),
                    false => values.propagate(objects, None, words[0]),
                }
            }
            MethodEffect::None | MethodEffect::InitializesClass => {
                self.propagate_to_result(place, used, values)?
            }
            MethodEffect::ObjectOnly if *index == 0 => {
                let mut has_changed = values.escape_derived(objects, used.value());
                has_changed |= self.propagate_to_result(place, used, values)?;
                values.change_object_only(objects, used.value()) || has_changed
            }
            MethodEffect::ObjectOnly if !values.has_escaped(words[0]) => {
                let has_changed = values.propagate(objects, None, words[0]);
                self.propagate_to_result(place, used, values)? || has_changed
            }
            _ => values.escape(objects),
        })
    }

    /// The method that the class declares which the deepest word on the stack has.
    fn known_receiver(&self, place: Place, depth: usize, called: &MemberId) -> Option<MemberId> {
        let kind = self.types_before(place).ok()?.stack_value(depth).ok()?.kind.descriptor();
        let class = kind.strip_prefix('L').and_then(|name| name.strip_suffix(';'));
        let method = MemberRef { class: class.unwrap_or(&kind), ..called.as_ref() };
        let classes = &self.method.class.shared.classes;
        Some(classes.find_declared_method(method, called.is_static)?.id)
    }

    /// `propagateToReturnValue`
    fn propagate_to_result(
        &self,
        place: Place,
        used: &Used,
        values: &mut Values,
    ) -> Result<bool> {
        let Used { instruction, handle, objects, .. } = used;
        values.escape_initialized_arrays(objects, used.value());
        let code = &self.analyses.cfg.code;
        let is_dropped = code.next(*handle).is_none_or(|next| {
            matches!(code.instruction(next).opcode, op::POP | op::POP2)
        });
        if instruction.produced() == 0 || matches!(place, Place::Thrower(_)) || is_dropped {
            return Ok(false);
        }
        Ok(values.propagate(objects, None, *self.values_after(place)?.frame.peek()?))
    }
}

/// A word that an instruction takes from the stack.
struct Used<'i> {
    instruction: &'i Instruction,
    handle: Handle,
    /// All that the instruction takes, the deepest first.
    words: &'i [ValueNumber],
    index: usize,
    objects: Objects,
}

impl Used<'_> {
    fn value(&self) -> ValueNumber {
        self.words[self.index]
    }
}
