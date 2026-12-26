//! What an analysis has to provide: a port of `DataflowAnalysis` and `AbstractDataflowAnalysis`.

use std::rc::Rc;

use crate::cfg::{BlockId, Cfg, Direction, EdgeId, Handle, Location};
use crate::java::JavaException;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AnalysisError {
    /// `MethodUnprofitableException`: the method has no code or too much. Never reported.
    Skipped,
    /// The message of a `DataflowAnalysisException` or `CFGBuilderException`.
    Failed(String),
    /// `ObligationAcquiredOrReleasedInLoopException`. Never reported.
    InLoop,
    /// A `RuntimeException`, which detectors don't catch.
    Thrown(Box<JavaException>),
}

impl From<JavaException> for AnalysisError {
    fn from(e: JavaException) -> Self {
        Self::Thrown(Box::new(e))
    }
}

pub type Result<T> = std::result::Result<T, AnalysisError>;

pub trait Analysis {
    type Fact: Clone;

    fn cfg(&self) -> &Rc<Cfg>;
    fn direction(&self) -> Direction;
    fn top(&self) -> Self::Fact;
    fn entry_fact(&self) -> Result<Self::Fact>;
    fn is_top(&self, fact: &Self::Fact) -> bool;
    fn is_same(&self, a: &Self::Fact, b: &Self::Fact) -> bool;
    fn transfer_instruction(&self, at: Location, fact: &mut Self::Fact) -> Result<()>;
    /// Merges what comes over an edge. `is_only` means that the block has no other such edge.
    fn meet(
        &self,
        fact: Self::Fact,
        edge: EdgeId,
        result: &mut Self::Fact,
        is_only: bool,
    ) -> Result<()>;
    fn describe(&self, fact: &Self::Fact) -> String;

    fn is_valid(&self, fact: &Self::Fact) -> bool {
        !self.is_top(fact)
    }

    /// Changes a fact on its way over an edge, before it is merged.
    fn transfer_edge(&self, _edge: EdgeId, _fact: &mut Self::Fact) -> Result<()> {
        Ok(())
    }

    /// Whether blocks are skipped whose predecessors did not change.
    fn skips_unchanged(&self) -> bool {
        true
    }

    fn start_iteration(&self) {}

    /// Prepares the fact at the start of a block for another visit.
    fn make_top(&self, fact: &mut Self::Fact) {
        *fact = self.top();
    }

    /// For analyses that keep the facts that they had when they last saw an instruction.
    fn recorded_before(&self, _: Location) -> Option<Self::Fact> {
        None
    }

    fn recorded_after(&self, _: Location) -> Option<Self::Fact> {
        None
    }

    /// The fact before the instruction `end`, or at the end of the block.
    fn transfer(
        &self,
        block: BlockId,
        end: Option<Handle>,
        start: &Self::Fact,
    ) -> Result<Self::Fact> {
        transfer_instructions(self, block, end, start)
    }
}

pub fn transfer_instructions<A: Analysis + ?Sized>(
    analysis: &A,
    block: BlockId,
    end: Option<Handle>,
    start: &A::Fact,
) -> Result<A::Fact> {
    let mut fact = start.clone();
    if !analysis.is_valid(&fact) {
        return Ok(fact);
    }
    let mut handles = analysis.cfg().block(block).handles();
    loop {
        let handle = match analysis.direction() {
            Direction::Forward => handles.next(),
            Direction::Backward => handles.next_back(),
        };
        match handle {
            Some(handle) if Some(handle) != end => {
                analysis.transfer_instruction(Location { handle, block }, &mut fact)?;
            }
            _ => return Ok(fact),
        }
    }
}
