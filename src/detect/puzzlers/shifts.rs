use super::{Found, Spot};
use crate::bugs::{BugAnnotation, IntAnnotation, HIGH_PRIORITY, LOW_PRIORITY, NORMAL_PRIORITY};
use crate::classfile::instructions::op;
use crate::stack::Constant;

/// Looks at shifts, and at what the next instruction does with the result of `>>>`.
#[derive(Default)]
pub struct Shifts {
    /// Of the last instruction, if it shifts by a constant amount.
    amount: Option<i32>,
    has_non_negative_value: bool,
}

impl Shifts {
    pub fn visit(&mut self, spot: &Spot, found: &mut Found) {
        let opcode = spot.at.opcode();
        let bits = match opcode {
            op::I2S => 16,
            op::I2B => 8,
            _ => 0,
        };
        if bits != 0
            && spot.at.previous[0] == op::IUSHR
            && !self.has_non_negative_value
            && self.amount.map_or(true, |amount| amount % bits != 0)
        {
            let kind = "ICAST_QUESTIONABLE_UNSIGNED_RIGHT_SHIFT";
            found.accumulate(spot, spot.bug(kind, NORMAL_PRIORITY));
        }
        *self = Self::default();
        if matches!(opcode, op::IUSHR | op::ISHR | op::ISHL) {
            *self = Self::of_shift(spot);
        }
        find_mistakes(spot, found);
    }

    /// Shifts that are not understood or have a constant value count as harmless, like those by 8.
    fn of_shift(spot: &Spot) -> Self {
        const HARMLESS: Option<i32> = Some(8);
        if spot.stack.depth() < 2 {
            return Self { amount: HARMLESS, has_non_negative_value: false };
        }
        let value = spot.stack.item(1);
        let value = value.borrow();
        let amount = match (&value.constant, &spot.stack.item(0).borrow().constant) {
            (Some(Constant::Int(1..)), _) => HARMLESS,
            (_, Some(Constant::Int(amount))) => Some(*amount),
            _ => None,
        };
        Self { amount, has_non_negative_value: value.is_non_negative() }
    }
}

fn find_mistakes(spot: &Spot, found: &mut Found) {
    match spot.at.opcode() {
        op::IADD => find_wrong_precedence(spot, found),
        op::IUSHR | op::ISHR | op::ISHL => find_bad_amount(spot, found),
        _ => {}
    }
}

/// `a << 8 + b`
fn find_wrong_precedence(spot: &Spot, found: &mut Found) {
    let method = spot.method;
    let next = method.opcode_after(&spot.at.instruction);
    if !matches!(next, Some(op::ISHL | op::LSHL)) || spot.stack.depth() < 3 {
        return;
    }
    let shifted = spot.stack.item(2);
    let shifted = shifted.borrow();
    let Some(Constant::Int(amount)) = spot.stack.item(1).borrow().constant else { return };
    let limit = if next == Some(op::LSHL) { 64 } else { 32 };
    if matches!(shifted.constant, Some(Constant::Int(1))) || amount >= limit {
        return;
    }
    let mut priority = LOW_PRIORITY;
    priority -= i32::from(amount == 8);
    priority -= i32::from(spot.at.previous[0] == op::IAND);
    let is_hash = method.method.name == "hashCode" && method.method.descriptor == "()I";
    let after_shift = method.code.bytecode.get(spot.at.instruction.next_pc() + 1);
    if is_hash && after_shift == Some(&op::IRETURN) {
        priority = HIGH_PRIORITY;
    }
    let mut bug = spot.bug("BSHIFT_WRONG_ADD_PRIORITY", priority);
    bug.annotations.push(shift(amount));
    bug.annotations.extend(method.value_source(&shifted, spot.pc()));
    bug.annotations.extend(method.value_source(&spot.stack.item(0).borrow(), spot.pc()));
    found.accumulate(spot, bug);
}

fn find_bad_amount(spot: &Spot, found: &mut Found) {
    if spot.stack.depth() < 2 {
        return;
    }
    let Some(Constant::Int(amount)) = spot.stack.item(0).borrow().constant else { return };
    let priority = match amount {
        0..=31 => return,
        ..=-1 => LOW_PRIORITY,
        32 if spot.method.method.name == "hashCode" => NORMAL_PRIORITY,
        _ => HIGH_PRIORITY,
    };
    let mut bug = spot.bug("ICAST_BAD_SHIFT_AMOUNT", priority);
    bug.annotations.push(shift(amount));
    bug.annotations.extend(spot.method.value_source(&spot.stack.item(1).borrow(), spot.pc()));
    found.accumulate(spot, bug);
}

fn shift(value: i32) -> BugAnnotation {
    BugAnnotation::Int(IntAnnotation { value, role: IntAnnotation::SHIFT_ROLE })
}
