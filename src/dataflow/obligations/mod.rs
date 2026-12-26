//! Port of `ObligationAnalysis`: which streams and the like a method still has to close.

mod actions;
mod states;

use std::rc::Rc;

use super::{
    transfer_instructions, Analysis, AnalysisError, Dataflow, MethodAnalyses, NullValues, Result,
};
use crate::analysis::{Action, Obligation, Obligations, RESULT_SET, STATEMENT};
use crate::cfg::{BlockId, Cfg, Direction, EdgeId, EdgeKind, Handle, Location};
use crate::classfile::instructions::op;
use crate::types::Type;
use actions::Actions;
pub use states::{Counts, OpenState, OpenStates};

pub struct OpenObligations<'a> {
    cfg: Rc<Cfg>,
    actions: Actions<'a>,
    nulls: Rc<Dataflow<NullValues<'a>>>,
    entry: OpenStates,
}

impl<'a> OpenObligations<'a> {
    /// `taken_over` are those that the method has to meet for its caller.
    pub fn new(
        analyses: &MethodAnalyses<'a>,
        obligations: &'a Obligations,
        taken_over: &[Obligation],
    ) -> Result<Self> {
        let types = analyses.types()?.clone();
        let nulls = analyses.null_values()?.clone();
        let mut open = Counts::new(obligations.count());
        taken_over.iter().for_each(|obligation| open.add(*obligation));
        let entry = match taken_over {
            [] => OpenStates::default(),
            _ => OpenStates {
                all: vec![OpenState { open, path: Vec::new() }],
                ..OpenStates::default()
            },
        };
        let actions = Actions::new(obligations, analyses.knowledge(), types);
        Ok(Self { cfg: analyses.cfg.clone(), actions, nulls, entry })
    }

    pub fn actions(&self, at: Location) -> Rc<[Action]> {
        self.actions.at(at, self.cfg.code.instruction(at.handle))
    }

    fn apply(&self, action: Action, block: BlockId, fact: &mut OpenStates) -> Result<()> {
        fact.apply(action, block, self.actions.obligations.count())
    }

    /// `comparesObligationTypeToNull`: what is known to be null where the edge leads.
    fn null_after(&self, edge: EdgeId) -> Result<Option<Obligation>> {
        let edge = self.cfg.edge(edge);
        let is_jump = match edge.kind {
            EdgeKind::IfCmp => true,
            EdgeKind::FallThrough => false,
            _ => return Ok(None),
        };
        let Some(handle) = self.cfg.block(edge.source).last() else { return Ok(None) };
        let at = Location { handle, block: edge.source };
        let depth = match self.cfg.code.instruction(handle).opcode {
            opcode @ (op::IFNULL | op::IFNONNULL) if (opcode == op::IFNULL) == is_jump => 0,
            opcode @ (op::IF_ACMPEQ | op::IF_ACMPNE) if (opcode == op::IF_ACMPEQ) == is_jump => {
                match self.compared_with_null(at)? {
                    Some(depth) => depth,
                    None => return Ok(None),
                }
            }
            _ => return Ok(None),
        };
        let types = self.actions.types.at(at)?;
        if !types.is_valid() {
            return Ok(None);
        }
        let kind: &Type = &types.stack_value(depth)?.kind;
        let found = self.actions.obligations.of_type(self.actions.knowledge.classes, kind);
        found.map_err(|_| AnalysisError::Failed("Missing class".to_owned()))
    }

    /// The depth of the other value if exactly one of two is null.
    fn compared_with_null(&self, at: Location) -> Result<Option<usize>> {
        let nulls = self.nulls.at(at)?.frame;
        if !nulls.is_valid() {
            return Ok(None);
        }
        Ok(match (nulls.stack_value(1)?.is_null(), nulls.stack_value(0)?.is_null()) {
            (true, false) => Some(0),
            (false, true) => Some(1),
            _ => None,
        })
    }
}

impl Analysis for OpenObligations<'_> {
    type Fact = OpenStates;

    fn cfg(&self) -> &Rc<Cfg> {
        &self.cfg
    }

    fn direction(&self) -> Direction {
        Direction::Forward
    }

    fn top(&self) -> OpenStates {
        OpenStates { is_top: true, ..OpenStates::default() }
    }

    fn entry_fact(&self) -> Result<OpenStates> {
        Ok(self.entry.clone())
    }

    fn is_top(&self, fact: &OpenStates) -> bool {
        fact.is_top
    }

    fn is_same(&self, a: &OpenStates, b: &OpenStates) -> bool {
        a.is_same(b)
    }

    fn transfer_instruction(&self, at: Location, fact: &mut OpenStates) -> Result<()> {
        self.actions(at).iter().try_for_each(|action| self.apply(*action, at.block, fact))
    }

    fn transfer(
        &self,
        block: BlockId,
        end: Option<Handle>,
        start: &OpenStates,
    ) -> Result<OpenStates> {
        let mut result = transfer_instructions(self, block, end, start)?;
        result.all.iter_mut().for_each(|state| state.path.push(block));
        Ok(result)
    }

    fn transfer_edge(&self, edge: EdgeId, fact: &mut OpenStates) -> Result<()> {
        let ends = self.cfg.edge(edge);
        if ends.kind.is_exception() {
            if !ends.has_checked_exceptions {
                fact.set_top();
                return Ok(());
            }
            fact.is_exceptional = true;
            let Some(handle) = self.cfg.block(ends.source).thrower else { return Ok(()) };
            for action in self.actions(Location { handle, block: ends.source }).iter() {
                if matches!(action, Action::Delete(_)) {
                    self.apply(*action, ends.target, fact)?;
                }
            }
        }
        if let Some(obligation) = self.null_after(edge)? {
            let obligations = self.actions.obligations;
            self.apply(Action::Delete(obligation), ends.target, fact)?;
            if obligations.name(obligation) == STATEMENT {
                if let Some(results) = obligations.by_name(RESULT_SET) {
                    self.apply(Action::Delete(results), ends.target, fact)?;
                }
            }
        }
        Ok(())
    }

    fn meet(
        &self,
        fact: OpenStates,
        _: EdgeId,
        result: &mut OpenStates,
        _: bool,
    ) -> Result<()> {
        if fact.is_top {
            return Ok(());
        }
        let overrides = !fact.is_exceptional && !fact.all.is_empty() && result.is_exceptional;
        if result.is_top || result.all.is_empty() || overrides {
            *result = fact;
        } else if result.is_exceptional || !fact.is_exceptional {
            result.merge(fact);
        }
        Ok(())
    }

    fn describe(&self, fact: &OpenStates) -> String {
        format!("{fact:?}")
    }
}
