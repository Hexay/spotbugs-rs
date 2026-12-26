//! Ports of `NonExceptionDominatorsAnalysis` and `NonExceptionPostDominatorsAnalysis`: blocks that
//! every way to a block, or from it, goes through. Exceptions are ignored.

use std::collections::BTreeSet;
use std::rc::Rc;

use super::{Analysis, Dataflow, Result};
use crate::cfg::{BlockId, Cfg, Direction, EdgeId, Handle, Location};

pub struct Dominators {
    cfg: Rc<Cfg>,
    direction: Direction,
}

/// `None` is top.
type Blocks = Option<BTreeSet<BlockId>>;

impl Dominators {
    /// Going backwards finds post-dominators.
    pub fn new(cfg: Rc<Cfg>, direction: Direction) -> Self {
        Self { cfg, direction }
    }
}

impl Dataflow<Dominators> {
    /// `getAllDominatedBy`, which includes `dominator`.
    pub fn dominated_by(&self, dominator: BlockId) -> impl Iterator<Item = BlockId> + '_ {
        self.cfg().blocks().filter(move |block| {
            self.result(*block).as_ref().is_some_and(|blocks| blocks.contains(&dominator))
        })
    }

    /// Other blocks that `dominator` dominates.
    pub fn strictly_dominated_by(&self, dominator: BlockId) -> impl Iterator<Item = BlockId> + '_ {
        self.dominated_by(dominator).filter(move |block| *block != dominator)
    }
}

impl Analysis for Dominators {
    type Fact = Blocks;

    fn cfg(&self) -> &Rc<Cfg> {
        &self.cfg
    }

    fn direction(&self) -> Direction {
        self.direction
    }

    fn top(&self) -> Blocks {
        None
    }

    fn entry_fact(&self) -> Result<Blocks> {
        Ok(Some(BTreeSet::new()))
    }

    fn is_top(&self, fact: &Blocks) -> bool {
        fact.is_none()
    }

    fn is_same(&self, a: &Blocks, b: &Blocks) -> bool {
        a == b
    }

    fn skips_unchanged(&self) -> bool {
        false
    }

    fn transfer_instruction(&self, _: Location, _: &mut Blocks) -> Result<()> {
        Ok(())
    }

    fn transfer(&self, block: BlockId, _: Option<Handle>, start: &Blocks) -> Result<Blocks> {
        let mut result = start.clone();
        result.iter_mut().for_each(|blocks| {
            blocks.insert(block);
        });
        Ok(result)
    }

    fn meet(&self, fact: Blocks, edge: EdgeId, result: &mut Blocks, _: bool) -> Result<()> {
        if self.cfg.edge(edge).kind.is_exception() {
            return Ok(());
        }
        match (fact, result) {
            (Some(fact), Some(result)) => result.retain(|block| fact.contains(block)),
            (fact @ Some(_), result) => *result = fact,
            (None, _) => {}
        }
        Ok(())
    }

    fn describe(&self, fact: &Blocks) -> String {
        format!("{fact:?}")
    }
}
