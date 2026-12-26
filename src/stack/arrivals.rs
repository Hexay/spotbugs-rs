//! What the stack looks like at an instruction that jumps or an exception lead to.

use super::item::{Item, ItemRef};
use super::jumps::JumpEntry;
use super::kind::SpecialKind::{NonzeroMeansNull, ZeroMeansNull};
use super::machine::OpcodeStack;
use super::merge::{merge, merge_lists};
use super::operands::{At, Result};
use crate::classfile::instructions::op;

impl OpcodeStack {
    pub(super) fn merge_jumps(&mut self, at: &At) -> Result<()> {
        let pc = at.pc();
        if let Some((_, one_means_null)) = self.null_test_result.filter(|(end, _)| *end == pc) {
            self.pop()?;
            self.is_top = false;
            let kind = if one_means_null { NonzeroMeansNull } else { ZeroMeansNull };
            let mut result = Item::new("I").of_kind(kind).at_pc(pc - 8);
            result.set_could_be_zero(true);
            self.push(result);
            self.null_test_result = None;
            return Ok(());
        }
        let is_boolean = !self.is_top && (self.one_zero_state == 3 || self.zero_one_state == 3);
        if is_boolean {
            self.pop()?;
            let mut result = Item::new("I");
            result.set_could_be_zero(true);
            self.push(result);
            self.one_zero_state = 0;
            self.zero_one_state = 0;
        }
        if let Some(JumpEntry { locals, stack }) = self.jumps.get(&pc) {
            self.reach_only_by_branch = false;
            if std::mem::take(&mut self.is_top) {
                self.locals = locals.borrow().clone();
                self.stack = stack.as_ref().map_or_else(Vec::new, |known| known.borrow().clone());
                return Ok(());
            }
            merge_lists(&mut self.locals, &locals.borrow());
            if let Some(stack) = stack.as_ref().filter(|_| !is_boolean) {
                merge_lists(&mut self.stack, &stack.borrow());
            }
        } else if self.reach_only_by_branch && !is_boolean {
            self.stack.clear();
            let caught = caught_exception(at);
            self.is_top = caught.is_none();
            if let Some(exception) = caught {
                self.push_shared(exception);
                self.reach_only_by_branch = false;
            }
        }
        Ok(())
    }

    /// Recognises booleans that the compiler makes out of jumps.
    pub(super) fn track_booleans(&mut self, at: &At) -> Result<()> {
        let opcode = at.opcode();
        let next = at.pc() + 3;
        let code = &at.subject.code.bytecode;
        if let (op::GOTO, Some(&next_opcode)) = (opcode, code.get(next as usize)) {
            let [last, second_last, ..] = at.previous;
            let is_boolean = |opcode| matches!(opcode, op::ICONST_0 | op::ICONST_1);
            let is_null_test = matches!(second_last, op::IFNULL | op::IFNONNULL);
            if is_boolean(last) && is_null_test && is_boolean(next_opcode) && last != next_opcode {
                let one_means_null = (last == op::ICONST_0) == (second_last == op::IFNULL);
                self.null_test_result = Some((next + 1, one_means_null));
                self.one_zero_state = 0;
                self.zero_one_state = 0;
            }
        }
        let skips_one_byte = opcode == op::GOTO && at.branch_target()? == at.pc() + 4;
        let advance = |state, first, second| match (opcode, state) {
            _ if opcode == first => 1,
            (op::GOTO, 1) if skips_one_byte => 2,
            (_, 2) if opcode == second => 3,
            _ => 0,
        };
        self.one_zero_state = advance(self.one_zero_state, op::ICONST_1, op::ICONST_0);
        self.zero_one_state = advance(self.zero_one_state, op::ICONST_0, op::ICONST_1);
        Ok(())
    }
}

fn caught_exception(at: &At) -> Option<ItemRef> {
    let handlers = at.subject.code.handlers.iter();
    let handlers = handlers.filter(|handler| i32::from(handler.handler_pc) == at.pc());
    let types = handlers.map(|handler| {
        let name = at.subject.class.constants.class_name(handler.catch_type);
        Item::new(&format!("L{};", name.unwrap_or("java/lang/Throwable"))).into_ref()
    });
    types.reduce(|a, b| merge(&a, &b))
}
