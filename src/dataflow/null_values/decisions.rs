//! What branches tell about null: `IsNullValueAnalysis.getDecision` and `PointerEqualityCheck`.

use super::frame::{Decision, NullFrame};
use super::value::NullValue;
use super::NullValues;
use crate::cfg::{BlockId, Cfg, Handle, Location, Operand};
use crate::classfile::instructions::op;
use crate::dataflow::{Dataflow, Result, ValueNumber, ValueNumbering};
use crate::types::Type;

/// The frames before two instructions of a block.
#[derive(Default)]
pub(super) struct Before {
    pub last: Option<NullFrame>,
    pub instance_check: Option<NullFrame>,
}

impl NullValues<'_> {
    /// For the branch at the end of a block.
    pub(super) fn decide(&self, block: BlockId, before: &Before) -> Result<Option<Decision>> {
        let Some((frame, last)) = before.last.as_ref().zip(self.cfg.block(block).last()) else {
            return Ok(None);
        };
        let at = Location { handle: last, block };
        let opcode = self.cfg.code.instruction(last).opcode;
        match opcode {
            op::IFEQ | op::IFNE => self.decide_instance_check(at, before),
            op::IF_ICMPEQ | op::IF_ICMPNE => {
                let numbers = self.numbers.at(at)?.frame;
                if numbers.stack_value(0)? != numbers.stack_value(1)? {
                    return Ok(None);
                }
                let taken = Some(NullValue::CHECKED_NON_NULL);
                Ok(Some(decision(None, taken, None, opcode == op::IF_ICMPEQ)))
            }
            op::IFNULL | op::IFNONNULL => {
                let number = *self.numbers.at(at)?.frame.peek()?;
                Ok(Some(decide_null_check(*frame.frame.peek()?, number, opcode == op::IFNULL)))
            }
            op::IF_ACMPEQ | op::IF_ACMPNE => {
                self.decide_comparison(at, frame, opcode == op::IF_ACMPEQ)
            }
            _ => Ok(None),
        }
    }

    fn decide_comparison(
        &self,
        at: Location,
        frame: &NullFrame,
        jumps_if_equal: bool,
    ) -> Result<Option<Decision>> {
        let numbers = self.numbers.at(at)?.frame;
        let (top, next) = (*frame.frame.stack_value(0)?, *frame.frame.stack_value(1)?);
        let is_known = |value: NullValue| value.is_null();
        Ok(match (is_known(top), is_known(next)) {
            (true, true) => {
                Some(decision(None, Some(NullValue::CHECKED_NULL), None, jumps_if_equal))
            }
            (true, false) => {
                Some(decide_null_check(next, *numbers.stack_value(1)?, jumps_if_equal))
            }
            (false, true) => Some(decide_null_check(top, *numbers.stack_value(0)?, jumps_if_equal)),
            _ if top.is_non_null() == next.is_non_null() => None,
            // Where both are equal, both are not null.
            _ => {
                let (depth, known, other) = match top.is_non_null() {
                    true => (1, top, next),
                    false => (0, next, top),
                };
                let number = Some(*numbers.stack_value(depth)?);
                Some(decision(number, Some(known), Some(other), jumps_if_equal))
            }
        })
    }

    fn decide_instance_check(&self, at: Location, before: &Before) -> Result<Option<Decision>> {
        let code = &self.cfg.code;
        let previous = code.previous(at.handle);
        let check = previous.filter(|h| code.instruction(*h).opcode == op::INSTANCEOF);
        let Some((check, frame)) = check.zip(before.instance_check.as_ref()) else {
            return Ok(None);
        };
        let value = *frame.frame.peek()?;
        let check = Location { handle: check, block: at.block };
        let number = Some(*self.numbers.at(check)?.frame.peek()?);
        // The two sides are in the order "is not an instance", "is an instance".
        let sides = if value.is_null() {
            (Some(value), None)
        } else {
            match (value.is_non_null(), self.is_always_instance(check)) {
                (true, true) => (None, Some(value)),
                (true, false) => return Ok(None),
                (false, true) => (Some(NullValue::CHECKED_NULL), Some(NullValue::CHECKED_NON_NULL)),
                (false, false) => (Some(value), Some(NullValue::CHECKED_NON_NULL)),
            }
        };
        let jumps_if_not = code.instruction(at.handle).opcode == op::IFEQ;
        Ok(Some(decision(number, sides.0, sides.1, jumps_if_not)))
    }

    /// Whether everything but null passes an `instanceof` check.
    fn is_always_instance(&self, check: Location) -> bool {
        let Ok(frame) = self.types.at(check) else { return false };
        let Ok(value) = frame.peek() else { return false };
        let Operand::Class { name, .. } = &self.cfg.code.instruction(check.handle).operand else {
            return false;
        };
        let wanted = Type::of_constant(name);
        value.kind.is_reference()
            && wanted.is_reference()
            && self.knowledge.classes.is_subtype_of(&value.kind, &wanted) == Ok(true)
    }
}

fn decision(
    value: Option<ValueNumber>,
    first: Option<NullValue>,
    second: Option<NullValue>,
    jumps_to_first: bool,
) -> Decision {
    let (jump, fall_through) = if jumps_to_first { (first, second) } else { (second, first) };
    Decision { value, jump, fall_through }
}

/// `handleIfNull`
fn decide_null_check(value: NullValue, number: ValueNumber, jumps_if_null: bool) -> Decision {
    let (null, non_null) = if value.is_null() {
        (Some(NullValue::CHECKED_NULL), None)
    } else if value.is_non_null() {
        (None, Some(if value.was_used() { value } else { NullValue::CHECKED_NON_NULL }))
    } else {
        (Some(NullValue::CHECKED_NULL), Some(NullValue::CHECKED_NON_NULL))
    };
    decision(Some(number), null, non_null, jumps_if_null)
}

/// Two parameters or the like that are known to differ after the start of the method.
pub(super) struct DistinctValues {
    values: (ValueNumber, ValueNumber),
    from: i32,
}

impl DistinctValues {
    /// Looks for a method that starts with `if (a == b) return …;`.
    pub fn find(cfg: &Cfg, numbers: &Dataflow<ValueNumbering>) -> Option<Self> {
        let code = &cfg.code;
        let opcode = |handle: Handle| code.instruction(handle).opcode;
        let locations = cfg.ordered_locations();
        let [_, first, second, test, rest @ ..] = locations.as_slice() else { return None };
        let is_load = |at: &Location| matches!(opcode(at.handle), op::ALOAD | op::ALOAD_0..=op::ALOAD_3);
        if !is_load(first) || !is_load(second) || opcode(test.handle) != op::IF_ACMPNE {
            return None;
        }
        let end = rest.iter().position(|at| {
            let instruction = code.instruction(at.handle);
            instruction.is_return() || instruction.opcode == op::ATHROW || instruction.is_branch()
        })?;
        let from = code.position(code.instruction(test.handle).target()?);
        let next = rest.get(end + 1)?;
        if code.instruction(rest[end].handle).is_branch() || code.position(next.handle) != from {
            return None;
        }
        let frame = numbers.at(*test).ok()?.frame;
        Some(Self { values: (*frame.stack_value(0).ok()?, *frame.stack_value(1).ok()?), from })
    }

    /// The value that is not null because `null` is.
    pub fn other_than(&self, null: ValueNumber, position: i32) -> Option<ValueNumber> {
        match self.values {
            _ if position < self.from => None,
            (a, b) if a == null => Some(b),
            (a, b) if b == null => Some(a),
            _ => None,
        }
    }
}
