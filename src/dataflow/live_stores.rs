//! Port of `LiveLocalStoreAnalysis`: which local variables are read later.

use std::collections::BTreeSet;
use std::rc::Rc;

use super::{Analysis, Result};
use crate::cfg::{Cfg, Direction, EdgeId, Location};
use crate::classfile::instructions::op;

pub struct LiveStores {
    cfg: Rc<Cfg>,
}

/// `None` is top. Otherwise the variables that are read, and those that are written before.
pub type LiveLocals = Option<Locals>;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Locals {
    pub alive: BTreeSet<u16>,
    pub killed: BTreeSet<u16>,
}

impl LiveStores {
    pub fn new(cfg: Rc<Cfg>) -> Self {
        Self { cfg }
    }
}

impl Analysis for LiveStores {
    type Fact = LiveLocals;

    fn cfg(&self) -> &Rc<Cfg> {
        &self.cfg
    }

    fn direction(&self) -> Direction {
        Direction::Backward
    }

    fn top(&self) -> LiveLocals {
        None
    }

    fn entry_fact(&self) -> Result<LiveLocals> {
        Ok(Some(Locals::default()))
    }

    fn is_top(&self, fact: &LiveLocals) -> bool {
        fact.is_none()
    }

    fn is_same(&self, a: &LiveLocals, b: &LiveLocals) -> bool {
        a == b
    }

    fn skips_unchanged(&self) -> bool {
        false
    }

    fn transfer_instruction(&self, at: Location, fact: &mut LiveLocals) -> Result<()> {
        let instruction = self.cfg.code.instruction(at.handle);
        let (Some(locals), Some(local)) = (fact, instruction.local()) else { return Ok(()) };
        if instruction.is_store() {
            locals.alive.remove(&local);
            locals.killed.insert(local);
        }
        if instruction.is_load() || matches!(instruction.opcode, op::IINC | op::RET) {
            locals.alive.insert(local);
            locals.killed.remove(&local);
        }
        Ok(())
    }

    fn meet(&self, fact: LiveLocals, _: EdgeId, result: &mut LiveLocals, _: bool) -> Result<()> {
        match (fact, result) {
            (Some(fact), Some(result)) => {
                result.alive.extend(fact.alive);
                result.killed.extend(fact.killed);
            }
            (fact @ Some(_), result) => *result = fact,
            (None, _) => {}
        }
        Ok(())
    }

    fn describe(&self, fact: &LiveLocals) -> String {
        let Some(locals) = fact else { return "[TOP]".to_owned() };
        let mentioned: BTreeSet<_> = locals.alive.union(&locals.killed).collect();
        let marks = mentioned.into_iter().map(|local| {
            let alive = if locals.alive.contains(local) { "L" } else { "" };
            let killed = if locals.killed.contains(local) { "k" } else { "" };
            format!("{local}{alive}{killed}")
        });
        format!("[ {}]", marks.collect::<Vec<_>>().join(", "))
    }
}
