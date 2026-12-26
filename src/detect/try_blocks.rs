//! What the exception handlers around an instruction tell about it.

use std::collections::HashSet;

use super::method_context::{line_at, MethodContext};
use crate::classfile::instructions::{op, Instruction, Instructions};
use crate::classfile::reader::Result;
use crate::classfile::ExceptionHandler;

const NULL_POINTER_EXCEPTION: &str = "java/lang/NullPointerException";
const THROWABLE: &str = "java/lang/Throwable";

impl MethodContext<'_> {
    fn caught_class(&self, handler: &ExceptionHandler) -> Option<&str> {
        let index = Some(handler.catch_type).filter(|index| *index != 0)?;
        self.class.class.constants.class_name(index).ok()
    }

    /// `Util.getSizeOfSurroundingTryBlock`: the smallest one that catches a class. In lines, which
    /// are guessed if there is no table.
    pub fn try_block_size(&self, caught: &str, pc: i32) -> Option<usize> {
        self.size_of_block(pc, |handler| self.caught_class(handler) == Some(caught))
    }

    /// The same for whatever is caught.
    pub fn any_try_block_size(&self, pc: i32) -> Option<usize> {
        self.size_of_block(pc, |_| true)
    }

    fn size_of_block(
        &self,
        pc: i32,
        is_relevant: impl Fn(&ExceptionHandler) -> bool,
    ) -> Option<usize> {
        let range = |handler: &ExceptionHandler| {
            i32::from(handler.start_pc)..=i32::from(handler.end_pc)
        };
        let handlers = self.code.handlers.iter();
        let around = handlers
            .filter(|handler| is_relevant(handler))
            .map(range)
            .filter(|range| range.contains(&pc));
        let tightest = around.min_by_key(|range| range.end() - range.start())?;
        Some(match self.line_numbers() {
            None => (tightest.end() - tightest.start() + 7) as usize / 8,
            Some(lines) => {
                let starts = lines.iter().map(|(start, _)| i32::from(*start));
                let until_end = starts.take_while(|start| start <= tightest.end());
                until_end.filter(|start| start >= tightest.start()).count()
            }
        })
    }

    /// `inExplicitCatchNullBlock`
    pub fn catches_null_explicitly(&self, pc: i32) -> bool {
        self.try_block_size(NULL_POINTER_EXCEPTION, pc).is_some()
    }

    /// `inIndirectCatchNullBlock`: in a small block that catches everything.
    pub fn catches_null_indirectly(&self, pc: i32) -> bool {
        let classes = ["java/lang/Exception", "java/lang/RuntimeException", THROWABLE];
        classes.iter().any(|class| self.try_block_size(class, pc).is_some_and(|size| size < 5))
    }

    /// `FindNullDeref.catchesNull`
    pub fn catches_null(&self, pc: i32) -> bool {
        CATCH_NULL.iter().any(|class| self.try_block_size(class, pc).is_some())
    }

    /// `isGeneratedCodeInCatchBlock`: what compilers make of try-with-resources.
    pub fn is_generated_for_resources(&self, pc: i32) -> Result<bool> {
        let is_general = |handler: &&ExceptionHandler| {
            handler.catch_type == 0 || self.caught_class(handler) == Some(THROWABLE)
        };
        let handlers: Vec<_> = self.code.handlers.iter().filter(is_general).collect();
        let line_of = |pc: i32| self.line_numbers().map_or(-1, |table| line_at(table, pc as usize));
        let instructions = Instructions::new(&self.code.bytecode).collect::<Result<Vec<_>>>()?;
        let line = line_of(pc);
        if line <= 0 {
            let follows = |handler: &&ExceptionHandler| {
                let mut pcs = instructions.iter().map(|instruction| instruction.pc as i32);
                pcs.find(|next| *next > handler.end_pc.into()) == Some(pc)
            };
            return Ok(handlers.iter().any(follows));
        }
        let starts: HashSet<i32> = handlers.iter().map(|h| line_of(h.start_pc.into())).collect();
        let ends: HashSet<i32> = handlers.iter().map(|h| line_of(h.end_pc.into())).collect();
        if handlers.len() < 2 || !starts.contains(&line) && !ends.contains(&line) {
            return Ok(false);
        }
        let is_relevant = |found: i32| found == line || starts.contains(&found);
        let (mut stores, mut suppresses, mut throws, mut closes) = (false, false, false, 0);
        for instruction in &instructions {
            let found = line_of(instruction.pc as i32);
            match instruction.opcode {
                op::ASTORE | op::ASTORE_0..=op::ASTORE_3 => stores |= is_relevant(found),
                op::ATHROW => throws |= is_relevant(found),
                op::INVOKEVIRTUAL | op::INVOKEINTERFACE => match self.called_name(instruction)? {
                    "close" => closes += i32::from(ends.contains(&found)),
                    "addSuppressed" => suppresses |= is_relevant(found),
                    _ => {}
                },
                _ => {}
            }
        }
        Ok(stores && suppresses && throws && closes >= 2)
    }

    fn called_name(&self, call: &Instruction) -> Result<&str> {
        Ok(self.class.class.constants.member(call.index())?.name)
    }
}

/// `catchTypesForNull`
pub const CATCH_NULL: [&str; 3] =
    [NULL_POINTER_EXCEPTION, "java/lang/RuntimeException", "java/lang/Exception"];
