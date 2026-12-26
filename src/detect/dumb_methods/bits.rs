use super::{Found, Spot};
use crate::bugs::{BugAnnotation, HIGH_PRIORITY, NORMAL_PRIORITY};
use crate::classfile::instructions::op;
use crate::stack::{Constant, Item, SpecialKind};

pub fn visit(spot: &Spot, found: &mut Found) {
    match spot.at.opcode() {
        op::IREM if spot.constant(0) == Some(Constant::Int(1)) => {
            found.accumulate(spot, spot.bug("INT_BAD_REM_BY_1", HIGH_PRIORITY));
        }
        op::IAND | op::LAND => find_vacuous(spot, -1, found),
        op::IOR | op::LOR | op::IXOR | op::LXOR => find_vacuous(spot, 0, found),
        _ => {}
    }
}

fn find_vacuous(spot: &Spot, neutral: i64, found: &mut Found) {
    let [previous, before, ..] = spot.at.previous;
    let is_neutral = spot.constant(0).and_then(|c| c.number_as_long()) == Some(neutral);
    if !is_neutral
        || !matches!(previous, op::LDC | op::ICONST_0 | op::ICONST_M1 | op::LCONST_0)
        || before == op::GOTO
        || spot.constant(1).is_some()
    {
        return;
    }
    let mut bug = spot.bug("INT_VACUOUS_BIT_OPERATION", NORMAL_PRIORITY);
    bug.annotations.push(BugAnnotation::string(&op::name(spot.at.opcode())));
    let item = spot.stack.item(1);
    let item = item.borrow();
    if item.register >= 0 {
        let variable = spot.method.local_variable(item.register, spot.at.pc(), item.pc);
        bug.annotations.push(BugAnnotation::LocalVariable(variable));
    }
    found.accumulate(spot, bug);
}

/// Looks for signed bytes that are combined with higher bits without a mask.
#[derive(Default)]
pub struct ByteAddition {
    /// Unless the next instruction casts the sum to a byte.
    is_suspicious: bool,
}

impl ByteAddition {
    pub fn visit(&mut self, spot: &Spot, found: &mut Found) {
        let opcode = spot.at.opcode();
        if self.is_suspicious && opcode != op::I2B {
            let kind = match spot.previous {
                op::LOR | op::IOR => "BIT_IOR_OF_SIGNED_BYTE",
                _ => "BIT_ADD_OF_SIGNED_BYTE",
            };
            let is_long = matches!(spot.previous, op::LOR | op::LADD);
            let priority = if is_long { HIGH_PRIORITY } else { NORMAL_PRIORITY };
            found.accumulate(spot, spot.bug(kind, priority));
            self.is_suspicious = false;
            return;
        }
        self.is_suspicious = matches!(opcode, op::IOR | op::LOR | op::IADD | op::LADD)
            && spot.stack.depth() >= 2
            && {
                let (a, b) = (spot.stack.item(0), spot.stack.item(1));
                let (a, b) = (&*a.borrow(), &*b.borrow());
                is_byte(a) && has_higher_bits(b) || has_higher_bits(a) && is_byte(b)
            };
    }
}

fn is_byte(item: &Item) -> bool {
    item.special_kind == SpecialKind::SignedByte
}

fn has_higher_bits(item: &Item) -> bool {
    item.special_kind == SpecialKind::Low8BitsClear && !item.has_int_constant(256)
}
