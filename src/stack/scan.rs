//! Walking through a method, with or without its stack, as in `OpcodeStackDetector`.

use super::machine::OpcodeStack;
use super::operands::{At, Subject};
use crate::classfile::instructions::{op, Instructions};
use crate::classfile::reader::Result;

pub(super) struct Walk<'a> {
    subject: Subject<'a>,
    instructions: Instructions<'a>,
    previous: [u8; 4],
}

impl<'a> Walk<'a> {
    pub fn new(subject: Subject<'a>) -> Self {
        let instructions = Instructions::new(&subject.code.bytecode);
        Self { subject, instructions, previous: [op::NOP; 4] }
    }
}

impl<'a> Iterator for Walk<'a> {
    type Item = Result<At<'a>>;

    fn next(&mut self) -> Option<Self::Item> {
        let previous = self.previous;
        Some(self.instructions.next()?.map(|instruction| {
            let opcode = if instruction.is_wide { op::WIDE } else { instruction.opcode };
            self.previous = [opcode, previous[0], previous[1], previous[2]];
            At { subject: self.subject, instruction, previous }
        }))
    }
}

/// The instructions of a method with the stack before each of them.
pub struct StackScan<'a> {
    pub stack: OpcodeStack,
    walk: Walk<'a>,
    current: Option<At<'a>>,
}

impl<'a> StackScan<'a> {
    pub fn new(subject: Subject<'a>) -> Self {
        Self { stack: OpcodeStack::for_detector(&subject), walk: Walk::new(subject), current: None }
    }

    /// For a detector that sets `Item::user_value`.
    pub fn with_user_values(subject: Subject<'a>) -> Self {
        let stack = OpcodeStack::with_user_values(&subject);
        Self { stack, walk: Walk::new(subject), current: None }
    }

    /// Moves to the next instruction whose stack is known. The others are not shown to detectors.
    pub fn next(&mut self) -> Result<Option<At<'a>>> {
        loop {
            match self.next_instruction()? {
                Some(_) if self.stack.is_top() => {}
                next => return Ok(next),
            }
        }
    }

    /// Like `next`, but also stops where the stack is unknown. The original calls `sawBranchTo` and
    /// `sawField` there, always after the instruction.
    pub fn next_instruction(&mut self) -> Result<Option<At<'a>>> {
        self.finish_instruction();
        let Some(at) = self.walk.next().transpose()? else { return Ok(None) };
        self.stack.prepare(&at);
        self.current = Some(at);
        Ok(Some(at))
    }

    /// Shows the stack after the current instruction before moving on.
    pub fn finish_instruction(&mut self) {
        if let Some(at) = self.current.take() {
            self.stack.execute(&at);
        }
    }
}
