//! Port of `NullDerefAndRedundantComparisonFinder`: turns facts about null into findings.

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::bugs::BugAnnotation;
use crate::cfg::{BlockId, Cfg, EdgeId, EdgeKind, Handle, Location};
use crate::classfile::instructions::op;
use crate::dataflow::{
    Dataflow, Locations, MethodAnalyses, NullValue, NullValues, Result, ValueNumber, ValueNumbering,
};
use crate::detect::method_context::{line_at, MethodContext};
use crate::java::JavaHashMap;

/// A null check that always fails.
pub struct NullDeref {
    pub at: Location,
    pub value: ValueNumber,
    pub null: NullValue,
    /// Whether copies of the instruction have the same fact.
    pub is_consistent: bool,
}

/// A test for null, or a comparison of two references, with a known result.
pub struct RedundantBranch {
    pub at: Location,
    pub first: NullValue,
    pub second: Option<NullValue>,
    pub infeasible: Option<EdgeId>,
}

/// One location per instruction, in their order.
pub type SortedLocations = BTreeMap<Handle, Location>;

/// A value that is null on some path, from where it is certainly dereferenced.
pub struct GuaranteedDeref {
    pub value: ValueNumber,
    /// What is known about it at the places where it is null.
    pub nulls: Vec<NullValue>,
    pub assigned: Locations,
    pub dereferenced: Locations,
    pub doomed: SortedLocations,
    pub variable: BugAnnotation,
    /// Found at a statement and not only on an edge.
    pub is_at_statement: bool,
}

#[derive(Default)]
pub struct Findings {
    pub derefs: Vec<NullDeref>,
    pub guaranteed: Vec<GuaranteedDeref>,
    pub redundant: Vec<RedundantBranch>,
}

#[derive(Default)]
struct Outcomes {
    same: bool,
    different: bool,
    undetermined: bool,
}

#[derive(Default)]
pub(super) struct Guaranteed {
    pub nulls: Vec<NullValue>,
    pub dereferenced: Locations,
}

pub(super) struct Finder<'m, 'a> {
    pub method: &'m MethodContext<'a>,
    pub analyses: &'m MethodAnalyses<'a>,
    pub cfg: &'m Cfg,
    pub nulls: &'m Dataflow<NullValues<'a>>,
    pub numbers: &'m Dataflow<ValueNumbering<'a>>,
    branches: Vec<(i32, RedundantBranch)>,
    /// By line.
    outcomes: HashMap<i32, Outcomes>,
    pub guaranteed: JavaHashMap<ValueNumber, Guaranteed>,
}

impl Findings {
    /// If an analysis fails, those found until then.
    // TODO: log the error.
    pub fn find<'a>(
        method: &MethodContext<'a>,
        analyses: &MethodAnalyses<'a>,
        repeated_lines: &HashSet<i32>,
    ) -> Self {
        let mut findings = Self::default();
        let _ = findings.search(method, analyses, repeated_lines);
        findings
    }

    fn search<'a>(
        &mut self,
        method: &MethodContext<'a>,
        analyses: &MethodAnalyses<'a>,
        repeated_lines: &HashSet<i32>,
    ) -> Result<()> {
        let nulls = analyses.null_values()?;
        let numbers = analyses.value_numbers()?;
        let tracks_dereferences = analyses.knowledge().effort.is_interprocedural();
        let dereferences = tracks_dereferences.then(|| analyses.dereferences()).transpose()?;
        let mut finder = Finder {
            method,
            analyses,
            cfg: &analyses.cfg,
            nulls,
            numbers,
            branches: Vec::new(),
            outcomes: HashMap::new(),
            guaranteed: JavaHashMap::default(),
        };
        finder.examine_blocks(&mut self.derefs)?;
        if let Some(dereferences) = dereferences {
            finder.examine_null_values(dereferences, &mut self.guaranteed)?;
        }
        self.redundant = finder.redundant_branches(repeated_lines);
        Ok(())
    }
}

impl Finder<'_, '_> {
    fn examine_blocks(&mut self, derefs: &mut Vec<NullDeref>) -> Result<()> {
        for block in self.cfg.blocks() {
            if self.cfg.is_null_check(block) {
                derefs.extend(self.examine_null_check(block)?);
            } else if let Some(handle) = self.cfg.block(block).last() {
                let opcode = self.cfg.code.instruction(handle).opcode;
                if matches!(opcode, op::IF_ACMPEQ | op::IF_ACMPNE | op::IFNULL | op::IFNONNULL) {
                    self.examine_branch(Location { handle, block }, opcode)?;
                }
            }
        }
        Ok(())
    }

    fn line(&self, handle: Handle) -> i32 {
        let pc = self.cfg.code.position(handle) as usize;
        self.method.line_numbers().map_or(-1, |table| line_at(table, pc))
    }

    /// Null or not, for the object that the null check in a block is for.
    fn checked_value(&self, thrower: Handle, block: BlockId) -> Result<Option<NullValue>> {
        let frame = &self.nulls.start(block).frame;
        let depth = self.cfg.code.instruction(thrower).consumed() - 1;
        frame.is_valid().then(|| frame.stack_value(depth).copied()).transpose()
    }

    fn examine_null_check(&self, block: BlockId) -> Result<Option<NullDeref>> {
        let Some(handle) = self.cfg.block(block).thrower else { return Ok(None) };
        let null = self.checked_value(handle, block)?.filter(|value| value.is_null());
        let numbers = &self.numbers.start(block).frame;
        let Some(null) = null.filter(|_| numbers.is_valid()) else { return Ok(None) };
        let code = &self.cfg.code;
        let instruction = code.instruction(handle);
        let value = *numbers.stack_value(instruction.consumed() - 1)?;
        let has_lines = self.method.line_numbers().is_some();
        let mut is_consistent = true;
        for other in self.cfg.blocks().filter(|other| self.cfg.is_null_check(*other)) {
            let is_copy = |thrower: &Handle| {
                *thrower != handle
                    && code.instruction(*thrower).opcode == instruction.opcode
                    && has_lines
                    && self.line(*thrower) == self.line(handle)
            };
            if let Some(thrower) = self.cfg.block(other).thrower.filter(is_copy) {
                let copied = self.checked_value(thrower, other)?;
                is_consistent &= copied.is_none_or(|copied| copied == null);
            }
        }
        Ok(Some(NullDeref { at: Location { handle, block }, value, null, is_consistent }))
    }

    fn examine_branch(&mut self, at: Location, opcode: u8) -> Result<()> {
        let frame = self.nulls.at(at)?.frame;
        if !frame.is_valid() {
            return Ok(());
        }
        let first = *frame.peek()?;
        let is_comparison = matches!(opcode, op::IF_ACMPEQ | op::IF_ACMPNE);
        let second = is_comparison.then(|| frame.stack_value(1).copied()).transpose()?;
        let line = self.line(at.handle);
        if line < 0 {
            return Ok(());
        }
        let is_same = match second {
            Some(second) => {
                let is_same = first.is_null() && second.is_null();
                let is_different = first.is_null() && second.is_non_null()
                    || first.is_non_null() && second.is_null();
                (is_same || is_different).then_some(is_same)
            }
            None => {
                let is_known = first.is_null() || first.is_non_null();
                is_known.then(|| first.is_null() == (opcode == op::IFNULL))
            }
        };
        let outcomes = self.outcomes.entry(line).or_default();
        let Some(is_same) = is_same else {
            outcomes.undetermined = true;
            return Ok(());
        };
        outcomes.same |= is_same;
        outcomes.different |= !is_same;
        let always_jumps = if is_comparison { is_same == (opcode == op::IF_ACMPEQ) } else { is_same };
        let kind = if always_jumps { EdgeKind::FallThrough } else { EdgeKind::IfCmp };
        let infeasible = self.cfg.outgoing_of_kind(at.block, kind);
        self.branches.push((line, RedundantBranch { at, first, second, infeasible }));
        Ok(())
    }

    /// Leaves out those that the compiler may have copied or made.
    fn redundant_branches(self, repeated: &HashSet<i32>) -> Vec<RedundantBranch> {
        let is_reported = |(line, branch): &(i32, RedundantBranch)| {
            let is_confused = self.outcomes.get(line).is_some_and(|outcomes| {
                outcomes.undetermined || outcomes.same && outcomes.different
            });
            if is_confused
                && (repeated.contains(line) || self.cfg.block(branch.at.block).is_in_jsr)
            {
                return false;
            }
            let pc = self.cfg.code.position(branch.at.handle);
            !self.method.code.handlers.iter().any(|handler| {
                let end = i32::from(handler.end_pc);
                handler.catch_type == 0
                    && handler.start_pc != handler.handler_pc
                    && (end..=end + 5).contains(&pc)
            })
        };
        let branches = self.branches.into_iter().filter(is_reported);
        branches.map(|(_, branch)| branch).collect()
    }
}
