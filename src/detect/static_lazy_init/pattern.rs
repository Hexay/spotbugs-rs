//! What `PatternMatcher` finds with the pattern of `LazyInit`: a load of a field, a test for null
//! and a store that the test dominates. Only static fields matter to the detector.

use std::collections::HashSet;

use crate::cfg::{BlockId, Cfg, EdgeKind, Handle, Instruction, Location, ENTRY};
use crate::classfile::instructions::op;
use crate::dataflow::{Dataflow, Dominators, MethodAnalyses, Result, ValueNumber, ValueNumbering};

pub struct Match {
    pub load: Handle,
    pub test: Handle,
    /// The block in which the instructions that create the object start.
    pub creation: BlockId,
    pub store: Location,
}

struct Matcher<'m, 'a> {
    cfg: &'m Cfg,
    analyses: &'m MethodAnalyses<'a>,
    numbers: &'m Dataflow<ValueNumbering<'a>>,
    dominators: &'m Dataflow<Dominators>,
    found: Vec<Match>,
}

/// The original also gives the matches for each instruction that could start the creation. They
/// have the same effect as the first one of their block.
pub fn find_matches(analyses: &MethodAnalyses) -> Result<Vec<Match>> {
    let mut matcher = Matcher {
        cfg: &analyses.cfg,
        analyses,
        numbers: analyses.value_numbers()?,
        dominators: analyses.dominators()?,
        found: Vec::new(),
    };
    let mut visited = HashSet::new();
    let mut work = vec![ENTRY];
    while let Some(block) = work.pop() {
        if !visited.insert(block) {
            continue;
        }
        for handle in matcher.cfg.block(block).handles() {
            if matcher.cfg.code.instruction(handle).opcode == op::GETSTATIC {
                matcher.follow_load(Location { handle, block })?;
            }
        }
        let targets = matcher.cfg.outgoing(block).iter().map(|e| matcher.cfg.edge(*e).target);
        work.extend(targets.filter(|target| !visited.contains(target)));
    }
    Ok(matcher.found)
}

impl Matcher<'_, '_> {
    fn follow_load(&mut self, load: Location) -> Result<()> {
        let value = *self.numbers.after(load)?.frame.peek()?;
        let block = self.cfg.block(load.block);
        let next = Location { handle: load.handle + 1, ..load };
        let tests = match block.contains(next.handle) {
            true => vec![next],
            false => self.first_instructions_after(load.block),
        };
        for test in tests {
            if self.is_null_test(test, value)? {
                self.follow_test(load, test)?;
            }
        }
        Ok(())
    }

    /// Without going back in a loop.
    fn first_instructions_after(&self, block: BlockId) -> Vec<Location> {
        let mut targets = Vec::new();
        for edge in self.cfg.outgoing(block) {
            let target = self.cfg.edge(*edge).target;
            if !self.analyses.search().is_back_edge(*edge) && !targets.contains(&target) {
                targets.push(target);
            }
        }
        let first = |block| match self.cfg.block(block).first() {
            Some(handle) => vec![Location { handle, block }],
            None => self.first_instructions_after(block),
        };
        targets.into_iter().flat_map(first).collect()
    }

    fn is_null_test(&self, at: Location, value: ValueNumber) -> Result<bool> {
        let is_test = match self.cfg.code.instruction(at.handle).opcode {
            op::IFNULL | op::IFNONNULL => true,
            op::IF_ACMPEQ | op::IF_ACMPNE => self.loads_null_before(at.handle),
            _ => false,
        };
        Ok(is_test && *self.numbers.at(at)?.frame.peek()? == value)
    }

    fn loads_null_before(&self, handle: Handle) -> bool {
        let before = (0..handle).rev().map(|handle| self.cfg.code.instruction(handle));
        let mut others = before.skip_while(|instruction| is_reference_load(instruction));
        others.next().is_some_and(|instruction| instruction.opcode == op::ACONST_NULL)
    }

    fn follow_test(&mut self, load: Location, test: Location) -> Result<()> {
        let is_jump_on_null =
            matches!(self.cfg.code.instruction(test.handle).opcode, op::IFNULL | op::IF_ACMPEQ);
        let kind = if is_jump_on_null { EdgeKind::IfCmp } else { EdgeKind::FallThrough };
        let edge = self.cfg.outgoing_of_kind(test.block, kind);
        if !edge.is_some_and(|edge| !self.analyses.search().is_back_edge(edge)) {
            return Ok(());
        }
        for creation in self.dominators.strictly_dominated_by(test.block) {
            let Some(first) = self.cfg.block(creation).first() else { continue };
            let blocks = self.cfg.blocks().filter(|block| {
                let dominators = self.dominators.result(*block).as_ref();
                *block == creation || dominators.is_some_and(|all| all.contains(&creation))
            });
            for block in blocks {
                for handle in self.cfg.block(block).handles() {
                    let store = Location { handle, block };
                    if (block != creation || handle > first) && self.stores_to(store, load)? {
                        let (load, test) = (load.handle, test.handle);
                        self.found.push(Match { load, test, creation, store });
                    }
                }
            }
        }
        Ok(())
    }

    /// Whether an instruction assigns the field that `load` loads.
    fn stores_to(&self, store: Location, load: Location) -> Result<bool> {
        let [store_to, loaded] = [store, load].map(|at| self.cfg.code.instruction(at.handle));
        if store_to.opcode != op::PUTSTATIC || store_to.member() != loaded.member() {
            return Ok(false);
        }
        self.numbers.at(store)?.frame.peek()?;
        Ok(true)
    }
}

fn is_reference_load(instruction: &Instruction) -> bool {
    matches!(
        instruction.opcode,
        op::ALOAD | op::ALOAD_0..=op::ALOAD_3 | op::GETFIELD | op::GETSTATIC
    )
}
