//! Port of `ReturnPathTypeAnalysis`: whether the method can still return normally.

use std::rc::Rc;

use super::{Analysis, Result};
use crate::cfg::{Cfg, Direction, EdgeId, Location, EXIT};

pub struct ReturnPathTypes {
    cfg: Rc<Cfg>,
}

impl ReturnPathTypes {
    pub fn new(cfg: Rc<Cfg>) -> Self {
        Self { cfg }
    }
}

impl Analysis for ReturnPathTypes {
    /// `None` is top.
    type Fact = Option<bool>;

    fn cfg(&self) -> &Rc<Cfg> {
        &self.cfg
    }

    fn direction(&self) -> Direction {
        Direction::Backward
    }

    fn top(&self) -> Option<bool> {
        None
    }

    fn entry_fact(&self) -> Result<Option<bool>> {
        Ok(Some(true))
    }

    fn is_top(&self, fact: &Option<bool>) -> bool {
        fact.is_none()
    }

    fn is_same(&self, a: &Option<bool>, b: &Option<bool>) -> bool {
        a == b
    }

    fn skips_unchanged(&self) -> bool {
        false
    }

    fn transfer_instruction(&self, _: Location, _: &mut Option<bool>) -> Result<()> {
        Ok(())
    }

    fn transfer_edge(&self, edge: EdgeId, fact: &mut Option<bool>) -> Result<()> {
        let edge = self.cfg.edge(edge);
        if edge.target == EXIT {
            *fact = Some(!edge.kind.is_exception());
        }
        Ok(())
    }

    fn meet(
        &self,
        fact: Option<bool>,
        _: EdgeId,
        result: &mut Option<bool>,
        _: bool,
    ) -> Result<()> {
        *result = match (fact, *result) {
            (Some(a), Some(b)) => Some(a || b),
            (a, b) => a.or(b),
        };
        Ok(())
    }

    fn describe(&self, fact: &Option<bool>) -> String {
        match fact {
            None => "[TOP]",
            Some(true) => "-",
            Some(false) => "X",
        }
        .to_owned()
    }
}
