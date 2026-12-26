//! `dup`, `pop`, `swap` and their variants. Copies share their item.

use super::machine::OpcodeStack;
use super::operands::{Result, StackError};
use crate::classfile::instructions::op;

impl OpcodeStack {
    pub(super) fn shuffle(&mut self, opcode: u8) -> Result<()> {
        match opcode {
            op::POP => self.pop().map(drop),
            op::POP2 => {
                let count = self.slots_of_two(0)?;
                self.pop_many(count)
            }
            op::SWAP => {
                let (first, second) = (self.pop()?, self.pop()?);
                self.push_shared(first);
                self.push_shared(second);
                Ok(())
            }
            op::DUP => self.copy_below(1, 0),
            op::DUP_X1 => self.copy_below(1, 1),
            op::DUP_X2 => {
                let skipped = self.slots_of_two(1)?;
                self.copy_below(1, skipped)
            }
            op::DUP2 => {
                let copied = self.slots_of_two(0)?;
                self.copy_below(copied, 0)
            }
            op::DUP2_X1 => {
                let copied = self.slots_of_two(0)?;
                self.copy_below(copied, 1)
            }
            _ => {
                let copied = self.slots_of_two(0)?;
                let skipped = self.slots_of_two(copied)?;
                self.copy_below(copied, skipped)
            }
        }
    }

    /// How many items make up two stack slots: one if the item is a long or double.
    fn slots_of_two(&self, offset: usize) -> Result<usize> {
        let item = self.stack.iter().rev().nth(offset).and_then(Option::as_ref);
        Ok(if item.ok_or(StackError)?.borrow().is_wide() { 1 } else { 2 })
    }

    /// Inserts a copy of the top items below them and the items that follow.
    fn copy_below(&mut self, copied: usize, skipped: usize) -> Result<()> {
        let at = self.stack.len().checked_sub(copied + skipped).ok_or(StackError)?;
        let top = self.stack[self.stack.len() - copied..].to_vec();
        self.stack.splice(at..at, top);
        Ok(())
    }
}
