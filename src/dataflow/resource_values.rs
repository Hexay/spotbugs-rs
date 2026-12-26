//! Port of `ResourceValueAnalysis`: where the instance of one resource is, and whether it is open.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use super::stack_moves::{model_move, model_plainly};
use super::{transfer_instructions, Analysis, Frame, Result};
use crate::cfg::{BlockId, Cfg, Direction, EdgeId, EdgeKind, Handle, Instruction, Location};
use crate::classfile::instructions::op;

/// Of two that are merged, the earlier one counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ResourceStatus {
    Escaped,
    Open,
    OpenOnException,
    ClosedWithoutOpened,
    Closed,
    Created,
    Nonexistent,
    NotOpenOnException,
}

/// The slots tell whether they hold the resource. The status also means something for an invalid
/// frame.
#[derive(Debug, Clone)]
pub struct ResourceFrame {
    pub slots: Frame<bool>,
    pub status: ResourceStatus,
}

/// `ResourceTracker` for one resource.
pub trait Resource {
    fn is_parameter(&self, _local: usize) -> bool {
        false
    }
    fn ignores_implicit_exceptions(&self) -> bool {
        false
    }
    /// `ignoreExceptionEdge`
    fn ignores_exception(&self, _edge: EdgeId) -> bool {
        false
    }
    fn is_closed_by(&self, instruction: &Instruction, frame: &ResourceFrame) -> Result<bool>;
    fn transfer(
        &self,
        at: Location,
        instruction: &Instruction,
        frame: &mut ResourceFrame,
    ) -> Result<()>;
}

pub struct ResourceValues<R> {
    cfg: Rc<Cfg>,
    resource: R,
    ignores_implicit_exceptions: bool,
    starts: RefCell<HashMap<BlockId, ResourceFrame>>,
}

impl ResourceFrame {
    /// The topmost words, lowest first, that an instruction consumes.
    pub fn consumed(&self, instruction: &Instruction) -> Result<&[bool]> {
        self.slots.top_words(instruction.consumed())
    }

    /// `ResourceValueFrameModelingVisitor`. `escapes` decides about a call, given the first word
    /// among its arguments that is the resource.
    pub fn model(
        &mut self,
        instruction: &Instruction,
        escapes: impl FnOnce(usize) -> bool,
        result: bool,
    ) -> Result<()> {
        let does_escape = match instruction.opcode {
            op::PUTFIELD | op::PUTSTATIC | op::AASTORE | op::ARETURN | op::CHECKCAST => {
                *self.slots.peek()?
            }
            op::INVOKEVIRTUAL..=op::INVOKEINTERFACE => {
                let argument = self.consumed(instruction)?.iter().position(|is_resource| *is_resource);
                argument.is_some_and(escapes)
            }
            _ => false,
        };
        if does_escape {
            self.status = ResourceStatus::Escaped;
        }
        if instruction.opcode != op::CHECKCAST && !model_move(&mut self.slots, instruction)? {
            model_plainly(&mut self.slots, instruction, &result)?;
        }
        Ok(())
    }
}

impl<R: Resource> ResourceValues<R> {
    pub fn new(cfg: Rc<Cfg>, resource: R, is_accurate: bool) -> Self {
        let ignores_implicit_exceptions = is_accurate && resource.ignores_implicit_exceptions();
        Self { cfg, resource, ignores_implicit_exceptions, starts: RefCell::default() }
    }

    /// Nothing if the edge is ignored.
    fn after_exception(&self, id: EdgeId, fact: ResourceFrame) -> Result<Option<ResourceFrame>> {
        let edge = self.cfg.edge(id);
        let is_implicit = !edge.has_explicit_exceptions;
        if self.ignores_implicit_exceptions && is_implicit || self.resource.ignores_exception(id) {
            return Ok(None);
        }
        let mut result = fact.clone();
        match fact.status {
            ResourceStatus::Open => result.status = ResourceStatus::OpenOnException,
            ResourceStatus::Closed => {}
            _ => result.status = ResourceStatus::NotOpenOnException,
        }
        if fact.slots.is_valid() {
            let next = self.cfg.successor(edge.source, EdgeKind::FallThrough);
            let thrower = self.cfg.block(edge.source).thrower.filter(|_| next.is_some());
            if let Some(thrower) = thrower {
                // A failed attempt to close the resource.
                if self.resource.is_closed_by(self.cfg.code.instruction(thrower), &fact)? {
                    result.status = ResourceStatus::Closed;
                }
            }
            if self.cfg.block(edge.target).is_handler() {
                result.slots.clear_stack();
                result.slots.push(false);
            }
        }
        Ok(Some(result))
    }

    /// Whether the resource is null where the edge leads.
    fn is_null_after(&self, edge: EdgeId, result: &ResourceFrame) -> Result<bool> {
        let edge = self.cfg.edge(edge);
        let is_jump = match edge.kind {
            EdgeKind::IfCmp => true,
            EdgeKind::FallThrough => false,
            _ => return Ok(false),
        };
        let Some(last) = self.cfg.block(edge.source).last() else { return Ok(false) };
        let is_null_check = match self.cfg.code.instruction(last).opcode {
            op::IFNULL => true,
            op::IFNONNULL => false,
            opcode @ (op::IF_ACMPEQ | op::IF_ACMPNE) if self.compares_with_null(last) => {
                opcode == op::IF_ACMPEQ
            }
            _ => return Ok(false),
        };
        if is_null_check != is_jump {
            return Ok(false);
        }
        let start = match edge.source == edge.target {
            true => Some(result.clone()),
            false => self.starts.borrow().get(&edge.source).cloned(),
        };
        let Some(start) = start.filter(|start| start.slots.is_valid()) else { return Ok(false) };
        let frame = self.transfer(edge.source, Some(last), &start)?.slots;
        Ok(frame.slots().last() == Some(&true))
    }

    /// Whether the word below the topmost one certainly is null, as far as two instructions tell.
    fn compares_with_null(&self, comparison: Handle) -> bool {
        let code = &self.cfg.code;
        let Some(top) = code.previous(comparison) else { return false };
        let Some(below) = code.previous(top) else { return false };
        code.instruction(top).produced() == 1
            && code.instruction(below).opcode == op::ACONST_NULL
    }
}

impl<R: Resource> Analysis for ResourceValues<R> {
    type Fact = ResourceFrame;

    fn cfg(&self) -> &Rc<Cfg> {
        &self.cfg
    }

    fn direction(&self) -> Direction {
        Direction::Forward
    }

    fn top(&self) -> ResourceFrame {
        let slots = Frame::top(self.cfg.code.max_locals);
        ResourceFrame { slots, status: ResourceStatus::Nonexistent }
    }

    /// The original keeps the status.
    fn make_top(&self, fact: &mut ResourceFrame) {
        fact.slots.set_top();
    }

    fn entry_fact(&self) -> Result<ResourceFrame> {
        let locals = (0..self.cfg.code.max_locals).map(|local| self.resource.is_parameter(local));
        let slots = Frame::with_locals(locals.collect());
        Ok(ResourceFrame { slots, status: ResourceStatus::Nonexistent })
    }

    fn is_top(&self, fact: &ResourceFrame) -> bool {
        fact.slots.is_top()
    }

    fn is_valid(&self, fact: &ResourceFrame) -> bool {
        fact.slots.is_valid()
    }

    fn is_same(&self, a: &ResourceFrame, b: &ResourceFrame) -> bool {
        a.status == b.status && a.slots.is_same(&b.slots, |a, b| a == b)
    }

    fn transfer(
        &self,
        block: BlockId,
        end: Option<Handle>,
        start: &ResourceFrame,
    ) -> Result<ResourceFrame> {
        if end.is_none() {
            self.starts.borrow_mut().insert(block, start.clone());
        }
        transfer_instructions(self, block, end, start)
    }

    fn transfer_instruction(&self, at: Location, fact: &mut ResourceFrame) -> Result<()> {
        self.resource.transfer(at, self.cfg.code.instruction(at.handle), fact)
    }

    fn meet(
        &self,
        fact: ResourceFrame,
        edge: EdgeId,
        result: &mut ResourceFrame,
        _: bool,
    ) -> Result<()> {
        let mut fact = match self.cfg.edge(edge).kind.is_exception() {
            true => match self.after_exception(edge, fact)? {
                Some(fact) => fact,
                None => return Ok(()),
            },
            false => fact,
        };
        let is_exception = self.cfg.edge(edge).kind.is_exception();
        if !is_exception
            && result.status == ResourceStatus::NotOpenOnException
            && fact.status == ResourceStatus::Closed
        {
            fact.status = ResourceStatus::ClosedWithoutOpened;
        }
        if self.is_null_after(edge, result)? {
            fact.status = ResourceStatus::Nonexistent;
        }
        if result.slots.is_top() {
            *result = fact;
            return Ok(());
        }
        if result.slots.starts_merge(&fact.slots) {
            for (slot, other) in result.slots.slots_mut().iter_mut().zip(fact.slots.slots()) {
                *slot |= *other;
            }
        }
        result.status = result.status.min(fact.status);
        Ok(())
    }

    fn describe(&self, fact: &ResourceFrame) -> String {
        let show = |_, is_resource: &bool| if *is_resource { "I" } else { "-" }.to_owned();
        format!("{}{:?}", fact.slots.describe("|", show), fact.status)
    }
}
