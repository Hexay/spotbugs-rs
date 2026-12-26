//! The effect of conditional jumps and `jsr` on the stack.

use super::constant::Constant;
use super::item::Item;
use super::kind::SpecialKind::NotSpecial;
use super::machine::OpcodeStack;
use super::operands::{At, Result};
use crate::classfile::instructions::op;

impl OpcodeStack {
    pub(super) fn compare_with_zero(&mut self, at: &At) -> Result<()> {
        let tested = self.pop()?;
        let opcode = at.opcode();
        if matches!(opcode, op::IFLT | op::IFLE) {
            self.register_tested_non_negative = tested.borrow().register;
        }
        let kind = tested.borrow().special_kind;
        if tested.borrow().value_could_be_negative() && opcode >= op::IFLT {
            self.forget_kinds(|item| item.special_kind == kind);
        }
        self.add_jump(at.pc(), at.branch_target()?);
        Ok(())
    }

    pub(super) fn compare_with_null(&mut self, at: &At) -> Result<()> {
        let tested = self.pop()?;
        self.add_jump(at.pc(), at.branch_target()?);
        let tested = tested.borrow();
        if at.opcode() == op::IFNULL {
            if tested.is_null && tested.register >= 0 {
                self.end_block();
            }
            return Ok(());
        }
        // The original has this the wrong way round: the value is null if this does not jump.
        let register = usize::try_from(tested.register).ok();
        if let Some(slot) = register.and_then(|register| self.locals.get_mut(register)) {
            *slot = Some(Item::null_of(&tested.signature).into_ref());
        }
        Ok(())
    }

    pub(super) fn compare_two(&mut self, at: &At) -> Result<()> {
        let (right, left) = (self.pop()?, self.pop()?);
        let target = at.branch_target()?;
        let outcome = known_outcome(at.opcode(), &left.borrow(), &right.borrow());
        match outcome {
            Some(true) => {
                self.add_jump(at.pc(), target);
                self.is_top = true;
                return Ok(());
            }
            Some(false) => {
                self.backwards_branch |= target <= at.pc();
                return Ok(());
            }
            None => {}
        }
        let is_minimum_test = |a: &Item, b: &Item| {
            a.has_int_constant(i32::MIN) && b.might_rarely_be_negative()
        };
        if is_minimum_test(&right.borrow(), &left.borrow())
            || is_minimum_test(&left.borrow(), &right.borrow())
        {
            self.forget_kinds(Item::might_rarely_be_negative);
        }
        self.add_jump(at.pc(), target);
        Ok(())
    }

    pub(super) fn call_subroutine(&mut self, at: &At) -> Result<()> {
        self.reach_only_by_branch = false;
        let target = at.branch_target()?;
        self.push(Item::new(""));
        self.add_jump(at.pc(), target);
        self.pop()?;
        if target < at.pc() {
            let depth = self.stack.len();
            self.stack = (0..depth).map(|_| Some(Item::null().into_ref())).collect();
        }
        self.is_top = false;
        Ok(())
    }

    fn forget_kinds(&mut self, is_outdated: impl Fn(&Item) -> bool) {
        for item in self.all_items() {
            if is_outdated(&item.borrow()) {
                item.borrow_mut().special_kind = NotSpecial;
            }
        }
    }
}

/// Whether the constants on both sides decide a comparison.
fn known_outcome(opcode: u8, left: &Item, right: &Item) -> Option<bool> {
    let constants = (&left.constant, &right.constant);
    if matches!(opcode, op::IF_ACMPEQ | op::IF_ACMPNE) {
        let differ = match constants {
            (Some(a), Some(b)) if a != b => true,
            (a, b) => a.is_some() && right.is_null || b.is_some() && left.is_null,
        };
        return differ.then_some(opcode == op::IF_ACMPNE);
    }
    let (Some(Constant::Int(a)), Some(Constant::Int(b))) = constants else { return None };
    Some(match opcode {
        op::IF_ICMPEQ => a == b,
        op::IF_ICMPNE => a != b,
        op::IF_ICMPLT => a < b,
        op::IF_ICMPGE => a >= b,
        op::IF_ICMPGT => a > b,
        _ => a <= b,
    })
}
