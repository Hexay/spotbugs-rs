//! Port of `FinallyDuplicatesInfoFactory`: finds the copies of `finally` blocks that the compiler
//! places on every way out of a `try` block.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::classfile::instructions::{op, Instruction, Instructions};
use crate::classfile::reader::Result;
use crate::classfile::Code;

/// Start and end of blocks.
type Blocks = BTreeMap<usize, usize>;

pub struct FinallyDuplicates<'a> {
    instructions: Vec<Instruction<'a>>,
    /// The copies of each block.
    copies: Vec<Blocks>,
}

impl<'a> FinallyDuplicates<'a> {
    pub fn find(code: &'a Code) -> Result<Self> {
        let mut found = Self { instructions: Vec::new(), copies: Vec::new() };
        let mut finally_blocks: Vec<(usize, Blocks)> = Vec::new();
        for handler in code.handlers.iter().filter(|handler| handler.catch_type == 0) {
            let start = usize::from(handler.handler_pc);
            let known = finally_blocks.iter().position(|(known, _)| *known == start);
            let index = known.unwrap_or_else(|| {
                finally_blocks.push((start, Blocks::new()));
                finally_blocks.len() - 1
            });
            if handler.start_pc != handler.handler_pc {
                let protected = &mut finally_blocks[index].1;
                protected.insert(handler.start_pc.into(), handler.end_pc.into());
            }
        }
        if finally_blocks.is_empty() {
            return Ok(found);
        }
        found.instructions = Instructions::new(&code.bytecode).collect::<Result<_>>()?;
        let handlers: BTreeSet<usize> = code.handlers.iter().map(|h| h.handler_pc.into()).collect();
        let targets = found.instructions.iter().filter_map(target).collect();
        let starts = Starts { handlers, targets };
        for (handler, protected) in finally_blocks {
            let copies = found.copies_of_block(handler, protected, &starts);
            found.copies.extend(copies.filter(|copies| copies.len() > 1));
        }
        Ok(found)
    }

    /// `MethodAnalysis.isDuplicatedLocation`: whether there is an earlier copy of an instruction.
    pub fn has_earlier_copy(&self, pc: usize) -> bool {
        self.copies_of(pc).first().is_some_and(|first| *first < pc)
    }

    /// `getDuplicates`: the positions of an instruction and of its copies.
    pub fn copies_of(&self, pc: usize) -> BTreeSet<usize> {
        let mut same = BTreeSet::from([pc]);
        loop {
            let known = same.len();
            for copies in &self.copies {
                let mut next = same.first().copied();
                while let Some(pc) = next {
                    same.extend(self.copies_in(copies, pc));
                    next = same.range(pc + 1..).next().copied();
                }
            }
            if same.len() == known || self.copies.len() == 1 {
                return same;
            }
        }
    }

    fn copies_in(&self, copies: &Blocks, pc: usize) -> Vec<usize> {
        let block = copies.range(..=pc).next_back().filter(|(_, end)| **end > pc);
        let Some((start, _)) = block else { return Vec::new() };
        let offset = self.number(pc) - self.number(*start);
        let position = |start: &usize| {
            let index = usize::try_from(self.number(*start) + offset).ok()?;
            Some(self.instructions.get(index)?.pc)
        };
        copies.keys().filter_map(position).collect()
    }

    /// The original returns a similar number for positions inside an instruction.
    fn number(&self, pc: usize) -> i64 {
        match self.instructions.binary_search_by_key(&pc, |instruction| instruction.pc) {
            Ok(index) => index as i64,
            Err(index) => index as i64 + 1,
        }
    }

    fn index_of(&self, pc: usize) -> Option<usize> {
        self.instructions.binary_search_by_key(&pc, |instruction| instruction.pc).ok()
    }

    /// `TryBlock.update`. The handler stores the exception, runs the block and throws it again.
    fn copies_of_block(
        &self,
        handler: usize,
        mut protected: Blocks,
        starts: &Starts,
    ) -> Option<Blocks> {
        let handler_index = self.index_of(handler)?;
        let is_astore = |i: &Instruction| i.opcode == op::ASTORE || is_short(i.opcode, op::ASTORE_0);
        let is_aload = |i: &Instruction| i.opcode == op::ALOAD || is_short(i.opcode, op::ALOAD_0);
        let store = self.instructions.get(handler_index).filter(|i| is_astore(i))?;
        let first = handler_index + 1;
        let mut last = first;
        loop {
            let instruction = self.instructions.get(last)?;
            if is_aload(instruction) && instruction.register() == store.register() {
                break;
            }
            if matches!(instruction.opcode, op::JSR | op::JSR_W) {
                return None;
            }
            last += 1;
        }
        self.instructions.get(last + 1).filter(|i| i.opcode == op::ATHROW)?;

        let start = self.instructions[first].pc;
        let end = self.instructions[last].pc;
        let copy_at = |index: usize| self.end_of_copy(first, index, end - start);
        let mut copies = Blocks::from([(start, end)]);
        protected.insert(handler, handler);
        let mut last_end = None;
        for (&next_start, &next_end) in &protected {
            if let Some(gap) = last_end.replace(next_end).filter(|gap| next_start > *gap) {
                self.find_copies(gap, next_start, starts, &copy_at, &mut copies);
            }
        }
        if let Some(copy_end) = copy_at(last + 2) {
            copies.insert(self.instructions[last + 2].pc, copy_end);
        }
        Some(copies)
    }

    /// Looks between two protected blocks. Without a copy at the start there are no others.
    fn find_copies(
        &self,
        start: usize,
        limit: usize,
        starts: &Starts,
        copy_at: &impl Fn(usize) -> Option<usize>,
        copies: &mut Blocks,
    ) {
        let copy_until_limit = |index| copy_at(index).filter(|end| *end <= limit);
        let Some(mut end) = self.index_of(start).and_then(copy_until_limit) else { return };
        copies.insert(start, end);
        while let Some(next) = starts.next(end + 1).filter(|next| *next <= limit) {
            let skipped_store = usize::from(starts.handlers.contains(&next));
            let Some(index) = self.index_of(next).map(|index| index + skipped_store) else { return };
            end = next;
            if let Some(copy_end) = copy_until_limit(index) {
                copies.insert(self.instructions[index].pc, copy_end);
                end = copy_end;
            }
        }
    }

    /// `equalBlocks`: the end of the block that starts at `copy` if it does the same as the one
    /// at `original`, maybe with other local variables.
    fn end_of_copy(&self, original: usize, copy: usize, length: usize) -> Option<usize> {
        if length == 0 {
            return None;
        }
        let start = self.instructions.get(original)?.pc;
        let mut variables = HashMap::new();
        for index in 0.. {
            let a = self.instructions.get(original + index)?;
            let b = self.instructions.get(copy + index)?;
            let is_equal = a.does_same(b)
                || uses_mapped_variable(a, b, &mut variables)
                || a.opcode == b.opcode
                    && target(a).zip(target(b)).is_some_and(|(to_a, to_b)| {
                        let offset_a = self.number(to_a) - original as i64;
                        let offset_b = self.number(to_b) - copy as i64;
                        offset_a == offset_b || to_a == start + length
                    });
            if !is_equal {
                return None;
            }
            if a.next_pc() - start >= length {
                return Some(b.next_pc());
            }
        }
        None
    }
}

/// Where a copy can start.
struct Starts {
    handlers: BTreeSet<usize>,
    targets: BTreeSet<usize>,
}

impl Starts {
    /// Nothing after the last handler or the last jump target.
    fn next(&self, pc: usize) -> Option<usize> {
        let handler = self.handlers.range(pc..).next()?;
        let target = self.targets.range(pc..).next()?;
        Some(*handler.min(target))
    }
}

/// The target of a jump, or the default of a switch.
fn target(instruction: &Instruction) -> Option<usize> {
    let default = || instruction.switch_targets().map(|(default, _)| default);
    instruction.branch_target().or_else(default).and_then(|target| target.try_into().ok())
}

/// One of the four instructions for the first registers.
fn is_short(opcode: u8, first: u8) -> bool {
    (first..first + 4).contains(&opcode)
}

/// Whether two loads or two stores use variables that correspond. Stores define which ones do.
fn uses_mapped_variable(
    a: &Instruction,
    b: &Instruction,
    variables: &mut HashMap<u16, u16>,
) -> bool {
    let (Some(first), Some(second)) = (a.register(), b.register()) else { return false };
    let kind = variable_kind(a.opcode);
    if kind.is_none() || kind != variable_kind(b.opcode) {
        return false;
    }
    match variables.get(&first) {
        Some(known) => *known == second,
        None if a.is_store() && a.opcode != op::IINC => {
            variables.insert(first, second);
            true
        }
        None => false,
    }
}

/// The long form of a load or store. `ret` does not count as using a variable.
fn variable_kind(opcode: u8) -> Option<u8> {
    match opcode {
        0x15..=0x19 | 0x36..=0x3A | op::IINC => Some(opcode),
        0x1A..=0x2D => Some(0x15 + (opcode - 0x1A) / 4),
        0x3B..=0x4E => Some(0x36 + (opcode - 0x3B) / 4),
        _ => None,
    }
}
