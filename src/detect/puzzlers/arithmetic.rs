use super::{Found, Spot};
use crate::bugs::{
    BugAnnotation, MethodAnnotation, HIGH_PRIORITY, LOW_PRIORITY, NORMAL_PRIORITY,
};
use crate::classfile::instructions::op;
use crate::stack::{Constant, Item, SpecialKind};

/// Looks for `int` products that become `long`.
pub struct Multiplication {
    factor: i32,
    /// The number of instructions since the last multiplication.
    distance: i32,
    has_parameter: bool,
    best_priority: i32,
}

impl Default for Multiplication {
    fn default() -> Self {
        Self {
            factor: 1,
            distance: 10000,
            has_parameter: false,
            best_priority: LOW_PRIORITY + 1,
        }
    }
}

impl Multiplication {
    pub fn visit(&mut self, spot: &Spot, found: &mut Found) {
        if spot.at.opcode() == op::IMUL {
            self.multiply(spot);
        } else {
            self.distance += 1;
        }
        if spot.previous != op::IMUL || spot.at.opcode() != op::I2L {
            return;
        }
        let mut priority = match self.factor {
            ..=4 => LOW_PRIORITY + 2,
            5..=10000 => NORMAL_PRIORITY + 1,
            10001..=3_600_000 => NORMAL_PRIORITY,
            _ => NORMAL_PRIORITY - 1,
        };
        if priority >= LOW_PRIORITY && !matches!(self.factor, 1000 | 60) && self.has_parameter {
            priority = NORMAL_PRIORITY;
        }
        if priority <= self.best_priority {
            self.best_priority = priority;
            found.accumulate(spot, spot.bug("ICAST_INTEGER_MULTIPLY_CAST_TO_LONG", priority));
        }
    }

    fn multiply(&mut self, spot: &Spot) {
        if self.distance != 1 {
            self.factor = 1;
            self.has_parameter = false;
        }
        self.distance = 0;
        if spot.stack.depth() < 2 {
            return;
        }
        for offset in 0..2 {
            let item = spot.stack.item(offset);
            let item = item.borrow();
            if let Some(Constant::Int(value)) = &item.constant {
                self.factor = value.wrapping_abs().wrapping_mul(self.factor);
            }
            self.has_parameter |= item.is_initial_parameter;
        }
    }
}

/// Looks for `i % 2 == 1` and `1 == i % 2`, which are wrong for negative numbers.
#[derive(Default)]
pub enum OddCheck {
    #[default]
    Start,
    TwoLoaded,
    Remainder,
    OneLoaded,
}

impl OddCheck {
    pub fn visit(&mut self, spot: &Spot, found: &mut Found) {
        let opcode = spot.at.opcode();
        let is_comparison = matches!(opcode, op::IF_ICMPEQ | op::IF_ICMPNE);
        let mut is_bad = false;
        *self = match self {
            Self::Start if opcode == op::ICONST_2 => Self::TwoLoaded,
            Self::TwoLoaded if opcode == op::IREM && could_be_negative(spot) => Self::Remainder,
            Self::Remainder if opcode == op::ICONST_1 => Self::OneLoaded,
            Self::Remainder if is_comparison => {
                is_bad = spot.stack.depth() >= 2
                    && matches!(spot.stack.item(1).borrow().constant, Some(Constant::Int(1)));
                Self::Start
            }
            Self::OneLoaded => {
                is_bad = is_comparison;
                Self::Start
            }
            _ => Self::Start,
        };
        if is_bad {
            found.accumulate(spot, spot.bug("IM_BAD_CHECK_FOR_ODD", NORMAL_PRIORITY));
        }
    }
}

fn could_be_negative(spot: &Spot) -> bool {
    let item = spot.stack.item(1);
    let item = item.borrow();
    !item.is_non_negative() && item.special_kind != SpecialKind::MathAbs
}

/// For an average that is used as index the bug is where it was computed.
pub fn find_wrong_operands(spot: &Spot, found: &mut Found) {
    let opcode = spot.at.opcode();
    if matches!(opcode, op::IALOAD..=op::SALOAD | op::IASTORE..=op::SASTORE) {
        // The original also takes the stored value for the index.
        let index = spot.stack.item(0);
        let index = index.borrow();
        if index.special_kind == SpecialKind::AverageComputedUsingDivision {
            let bug = spot.bug("IM_AVERAGE_COMPUTATION_COULD_OVERFLOW", NORMAL_PRIORITY);
            let line = spot.method.source_line_at(usize::try_from(index.pc).unwrap_or(spot.pc()));
            found.accumulated.add(bug, line, found.bugs);
        }
    }
    if opcode == op::IMUL && matches!(spot.at.previous, [op::SIPUSH | op::BIPUSH, op::IREM, ..]) {
        found.accumulate(spot, spot.bug("IM_MULTIPLYING_RESULT_OF_IREM", LOW_PRIORITY));
    }
}

pub fn find_sign_mistakes(spot: &Spot, found: &mut Found) {
    match spot.at.opcode() {
        op::LAND => {
            let (rhs, lhs) = (spot.stack.item(0), spot.stack.item(1));
            let (rhs, lhs) = (rhs.borrow(), lhs.borrow());
            let (mask, value): (_, &Item) =
                if rhs.constant.is_some() { (&rhs.constant, &lhs) } else { (&lhs.constant, &rhs) };
            let mask = mask.as_ref().and_then(Constant::number_as_long);
            if !matches!(mask, Some(0xEFFF_FFFF | -0x1000_0000_0000_0001)) {
                return;
            }
            let mut bug = spot.bug("TESTING", HIGH_PRIORITY);
            let text = "Possible failed attempt to mask lower 31 bits of an int";
            bug.annotations.push(BugAnnotation::string(text));
            bug.annotations.extend(spot.method.value_source(value, spot.pc()));
            found.accumulate(spot, bug);
        }
        op::INEG => {
            let item = spot.stack.item(0);
            let item = item.borrow();
            let Some(method) = item.returned_by() else { return };
            if !matches!(&*method.name, "compareTo" | "compare") {
                return;
            }
            let mut bug = spot.bug("RV_NEGATING_RESULT_OF_COMPARETO", NORMAL_PRIORITY);
            let called = spot.method.class.known_method(method, MethodAnnotation::CALLED_ROLE);
            bug.annotations.push(called);
            bug.annotations.extend(spot.method.value_source(&item, spot.pc()));
            found.accumulate(spot, bug);
        }
        _ => {}
    }
}
