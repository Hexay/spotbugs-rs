use super::{Found, Spot};
use crate::bugs::{BugAccumulator, BugInstance, BugReporter, SourceLine, HIGH_PRIORITY, LOW_PRIORITY};
use crate::classfile::instructions::op;
use crate::stack::{Constant, SpecialKind};

/// Looks for `Math.abs` of random and hash values, which may be `Integer.MIN_VALUE`.
#[derive(Default)]
pub struct AbsoluteValues {
    accumulated: BugAccumulator,
    pending: Option<Pending>,
    /// The method seems to know about the problem.
    loads_min_value: bool,
}

struct Pending {
    bug: BugInstance,
    line: SourceLine,
    /// The next instruction does not count yet.
    is_new: bool,
}

pub fn is_math(class: &str) -> bool {
    matches!(class, "java/lang/Math" | "java/lang/StrictMath")
}

impl AbsoluteValues {
    pub fn visit(&mut self, spot: &Spot, found: &mut Found) {
        let opcode = spot.at.opcode();
        let is_min_value = |constant: Constant| {
            matches!(constant, Constant::Int(i32::MIN) | Constant::Long(i64::MIN))
        };
        if spot.at.instruction.loaded_index().is_some()
            && spot.at.loaded_constant().is_ok_and(|(_, constant)| is_min_value(constant))
        {
            *self = Self { loads_min_value: true, ..Self::default() };
        }
        match self.pending.take() {
            Some(pending) if pending.is_new => {
                self.pending = Some(Pending { is_new: false, ..pending });
            }
            Some(mut pending) => {
                let divisor = || spot.constant(0).and_then(|value| value.number_as_int());
                if opcode == op::IREM && divisor().is_some_and(is_power_of_two) {
                    pending.bug.priority = LOW_PRIORITY;
                }
                self.accumulated.add(pending.bug, pending.line, found.bugs);
            }
            None => {}
        }
        let is_abs = |class, name| is_math(class) && name == "abs";
        if self.loads_min_value
            || opcode != op::INVOKESTATIC
            || !spot.called.is_some_and(|called| is_abs(called.class, called.name))
        {
            return;
        }
        let kind = match spot.stack.item(0).borrow().special_kind {
            SpecialKind::RandomInt => "RV_ABSOLUTE_VALUE_OF_RANDOM_INT",
            SpecialKind::HashcodeInt => "RV_ABSOLUTE_VALUE_OF_HASHCODE",
            _ => return,
        };
        self.pending = Some(Pending {
            bug: spot.bug(kind, HIGH_PRIORITY),
            line: spot.method.source_line_at(spot.pc()),
            is_new: true,
        });
    }

    pub fn finish(mut self, bugs: &mut BugReporter) {
        if let Some(pending) = self.pending.take() {
            self.accumulated.add(pending.bug, pending.line, bugs);
        }
        if !self.loads_min_value {
            self.accumulated.report_as("absolute values", bugs);
        }
    }
}

fn is_power_of_two(value: i32) -> bool {
    value > 0 && value.count_ones() == 1
}
