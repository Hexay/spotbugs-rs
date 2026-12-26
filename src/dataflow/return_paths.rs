//! Port of `ReturnPathAnalysis`: how the method can end.

use std::rc::Rc;

use super::{Analysis, Result};
use crate::cfg::{Cfg, Direction, EdgeId, EdgeKind, Location};

pub struct ReturnPaths {
    cfg: Rc<Cfg>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReturnPath {
    Top,
    Exits,
    Throws,
    ExitsOrThrows,
    Returns,
}

impl ReturnPaths {
    pub fn new(cfg: Rc<Cfg>) -> Self {
        Self { cfg }
    }
}

impl Analysis for ReturnPaths {
    type Fact = ReturnPath;

    fn cfg(&self) -> &Rc<Cfg> {
        &self.cfg
    }

    fn direction(&self) -> Direction {
        Direction::Forward
    }

    fn top(&self) -> ReturnPath {
        ReturnPath::Top
    }

    fn entry_fact(&self) -> Result<ReturnPath> {
        Ok(ReturnPath::Returns)
    }

    fn is_top(&self, fact: &ReturnPath) -> bool {
        *fact == ReturnPath::Top
    }

    fn is_same(&self, a: &ReturnPath, b: &ReturnPath) -> bool {
        a == b
    }

    fn skips_unchanged(&self) -> bool {
        false
    }

    fn transfer_instruction(&self, _: Location, _: &mut ReturnPath) -> Result<()> {
        Ok(())
    }

    fn meet(&self, fact: ReturnPath, edge: EdgeId, result: &mut ReturnPath, _: bool) -> Result<()> {
        use ReturnPath::{Exits, ExitsOrThrows, Returns, Throws, Top};
        let fact = match self.cfg.edge(edge).kind {
            EdgeKind::UnhandledException => Throws,
            EdgeKind::Exit => Exits,
            _ => fact,
        };
        *result = match (fact, *result) {
            (Returns, _) | (_, Returns) => Returns,
            (Top, other) | (other, Top) => other,
            (Exits, Exits) => Exits,
            (Throws, Throws) => Throws,
            _ => ExitsOrThrows,
        };
        Ok(())
    }

    fn describe(&self, fact: &ReturnPath) -> String {
        let text = match fact {
            ReturnPath::Top => "[TOP]",
            ReturnPath::Exits => "[EXIT]",
            ReturnPath::Throws => "[UE]",
            ReturnPath::ExitsOrThrows => "[EXIT_UE]",
            ReturnPath::Returns => "[RETURNS]",
        };
        text.to_owned()
    }
}
