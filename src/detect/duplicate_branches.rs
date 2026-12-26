//! Port of `DuplicateBranches`: the same code in both branches of an `if` or in several cases of a
//! `switch`.

use std::collections::{HashMap, HashSet};

use super::context::ClassContext;
use super::method_context::{line_at, MethodContext};
use crate::bugs::{BugAnnotation, BugInstance, BugReporter, SourceLine, LOW_PRIORITY, NORMAL_PRIORITY};
use crate::cfg::{BlockId, Cfg, EdgeKind, Handle};
use crate::classfile::instructions::Instructions;
use crate::classfile::reader::Result;
use crate::java::{self, BigInteger, JavaHashMap};

/// The original throws an exception.
// TODO: log it.
struct Failure;

type Checked<T> = std::result::Result<T, Failure>;

const MAX_PER_METHOD: usize = 2;

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    for method in class.methods_with_code() {
        let mut found = Vec::new();
        // What was found before a failure still counts.
        let find = || {
            // TODO: log the exceptions that this stands for.
            let Ok(analyses) = method.analyses() else { return Err(Failure) };
            Branches { method: &method, cfg: &analyses.cfg }.find_all(&mut found)
        };
        if let Err(e) = java::catch(find) {
            let message = "Failure examining basic blocks in Duplicate Branches detector";
            class.shared.classes.problems.log_exception(message.to_owned(), e);
        }
        if found.len() <= MAX_PER_METHOD {
            found.into_iter().for_each(|bug| bugs.report(bug));
        }
    }
    Ok(())
}

struct Branches<'a> {
    method: &'a MethodContext<'a>,
    cfg: &'a Cfg,
}

impl Branches<'_> {
    fn find_all(&self, found: &mut Vec<BugInstance>) -> Checked<()> {
        for block in self.cfg.blocks() {
            match self.cfg.outgoing(block).len() {
                0 | 1 => {}
                2 => found.extend(self.if_else(block)?),
                _ => self.switch(block, found)?,
            }
        }
        Ok(())
    }

    fn if_else(&self, block: BlockId) -> Checked<Option<BugInstance>> {
        let last_target = |kind| {
            let mut edges = self.cfg.outgoing(block).iter().rev().map(|id| self.cfg.edge(*id));
            edges.find(|edge| edge.kind == kind).map(|edge| edge.target)
        };
        let branches = last_target(EdgeKind::FallThrough).zip(last_target(EdgeKind::IfCmp));
        let starts = branches.and_then(|(a, b)| {
            self.first_instruction(a).zip(self.first_instruction(b))
        });
        let Some((then_start, else_start)) = starts else { return Ok(None) };
        let else_start = self.position(else_start);
        let then_end = self.last_before(then_start, else_start)?;
        let then_start = self.position(then_start);
        let end = self.cfg.code.instruction(then_end);
        let Some(else_end) = end.target().filter(|_| end.is_goto()) else { return Ok(None) };
        let then_end = self.position(then_end);
        let last = self.cfg.code.previous(else_end);
        let else_end = self.position(else_end);
        if then_end >= else_start
            || then_end - then_start != else_end - else_start
            || then_end <= then_start
            || self.code(then_start, then_end)? != self.code(else_start, else_end)?
        {
            return Ok(None);
        }
        let else_end = last.map_or(else_end, |last| self.position(last));
        let mut bug = self.method.plain_bug("DB_DUPLICATE_BRANCHES", NORMAL_PRIORITY);
        bug.annotations.extend([
            BugAnnotation::SourceLine(self.range(then_start, then_end)?),
            BugAnnotation::SourceLine(self.range(else_start, else_end)?),
        ]);
        Ok(Some(bug))
    }

    fn switch(&self, block: BlockId, found: &mut Vec<BugInstance>) -> Checked<()> {
        let mut starts = Vec::new();
        let mut before = HashMap::new();
        for id in self.cfg.outgoing(block) {
            let edge = self.cfg.edge(*id);
            if !matches!(edge.kind, EdgeKind::Switch | EdgeKind::SwitchDefault) {
                return Ok(());
            }
            let Some(first) = self.first_instruction(edge.target) else { continue };
            starts.push(self.position(first));
            if let Some(previous) = self.cfg.code.previous(first) {
                before.insert(self.position(first), previous);
            }
        }
        if starts.len() < 2 {
            return Ok(());
        }
        starts.sort_unstable();
        let count = starts.len();
        starts.push(self.final_target(starts[count - 1], &before.values().copied().collect()));

        // A `nop` at the start of a clause means nothing for the number.
        let mut clauses: JavaHashMap<BigInteger, Vec<usize>> = JavaHashMap::new();
        for i in 0..count {
            if starts[i] + 7 >= starts[i + 1] {
                continue;
            }
            let mut end = starts[i + 1];
            if let Some(last) = before.get(&end) {
                let instruction = self.cfg.code.instruction(*last);
                if instruction.is_goto() {
                    end = self.position(*last);
                } else if !instruction.is_return()
                    && (i + 2 < count || i + 1 < count && starts[count] != starts[count - 1])
                {
                    continue;
                }
            }
            let code = BigInteger::from_bytes(self.code(starts[i], end)?);
            clauses.compute_if_absent(code, Vec::new).push(i);
        }
        for (_, same) in clauses.iter().filter(|(_, same)| same.len() > 1) {
            let mut bug = self.method.plain_bug("DB_DUPLICATE_SWITCH_CLAUSES", LOW_PRIORITY);
            for i in same {
                let line = self.range(starts[*i], starts[i + 1] - 1)?;
                bug.annotations.push(BugAnnotation::SourceLine(line));
            }
            found.push(bug);
        }
        Ok(())
    }

    /// Guesses where the last case ends, from where the other cases jump to.
    fn final_target(&self, last_start: i32, ends: &HashSet<Handle>) -> i32 {
        let mut furthest = 0;
        let mut last_case = None;
        for block in self.cfg.blocks() {
            let Some((first, last)) = self.cfg.block(block).range else { continue };
            if ends.contains(&last) {
                let edges = self.cfg.outgoing(block).iter().map(|id| self.cfg.edge(*id));
                let targets = edges.filter(|edge| edge.kind == EdgeKind::Goto);
                let targets = targets.filter_map(|edge| self.first_instruction(edge.target));
                furthest = targets.map(|first| self.position(first)).fold(furthest, i32::max);
            } else if self.position(first) == last_start {
                last_case = Some(last);
            }
        }
        match last_case {
            Some(last) if furthest < last_start => {
                self.position(last) + self.cfg.code.instruction(last).length() as i32
            }
            _ => furthest,
        }
    }

    /// Follows the block as long as there are no instructions.
    fn first_instruction(&self, mut block: BlockId) -> Option<Handle> {
        loop {
            if let Some(first) = self.cfg.block(block).first() {
                return Some(first);
            }
            block = self.cfg.successor(block, EdgeKind::FallThrough)?;
        }
    }

    fn last_before(&self, start: Handle, end: i32) -> Checked<Handle> {
        let (mut last, mut handle) = (start, start);
        while self.position(handle) < end {
            last = handle;
            handle = self.cfg.code.next(handle).ok_or(Failure)?;
        }
        Ok(last)
    }

    /// The bytecode in a range. Jumps out of it have their absolute target instead of an offset.
    fn code(&self, start: i32, end: i32) -> Checked<Vec<u8>> {
        let bytecode = &self.method.code.bytecode;
        let (start, end) = (start as usize, end as usize);
        let mut code = bytecode.get(start..end).ok_or(Failure)?.to_vec();
        for instruction in Instructions::new(bytecode).flatten() {
            if instruction.pc < start {
                continue;
            }
            if instruction.pc >= end {
                break;
            }
            let Some(target) = instruction.branch_target() else { continue };
            if target >= end as i64 {
                let after = instruction.next_pc() - start;
                code[after - 2..after].copy_from_slice(&(target as u16).to_be_bytes());
            }
        }
        Ok(code)
    }

    fn range(&self, start: i32, end: i32) -> Checked<SourceLine> {
        if start > end {
            return Err(Failure);
        }
        let lines = self.method.line_numbers().map_or((-1, -1), |table| {
            (line_at(table, start as usize), line_at(table, end as usize))
        });
        Ok(self.method.class.source_line(lines, (start, end)))
    }

    fn position(&self, handle: Handle) -> i32 {
        self.cfg.code.position(handle)
    }
}
