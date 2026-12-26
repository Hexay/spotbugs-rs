//! The graph of one subroutine, that is of the method itself or of the target of a `jsr`.

use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};

use super::graph::{BlockId, Cfg, EdgeKind, ENTRY, EXIT};
use super::handlers::HandlerMap;
use super::instruction::Handle;
use super::throwers::can_throw;
use super::CfgError;
use crate::classfile::instructions::op;

/// An edge that leaves a subroutine for one of its callers.
pub(super) struct Escape {
    pub target: Handle,
    pub kind: EdgeKind,
}

pub(super) struct Subroutine {
    pub start: Handle,
    pub cfg: Cfg,
    pub returning: BTreeSet<BlockId>,
    pub exiting: BTreeSet<BlockId>,
    pub throwing: BTreeSet<BlockId>,
    pub escapes: HashMap<BlockId, Vec<Escape>>,
    instructions: HashSet<Handle>,
    block_of: HashMap<Handle, BlockId>,
    work: VecDeque<(Handle, BlockId)>,
}

/// What is known across subroutines while they are built.
pub(super) struct Progress<'a> {
    pub handlers: &'a HandlerMap,
    /// Instructions that belong to some subroutine already.
    pub used: HashSet<Handle>,
    /// Targets of `jsr` instructions that were found.
    pub called: Vec<Handle>,
}

impl Subroutine {
    pub fn new(start: Handle, cfg: Cfg) -> Self {
        Self {
            start,
            cfg,
            returning: BTreeSet::new(),
            exiting: BTreeSet::new(),
            throwing: BTreeSet::new(),
            escapes: HashMap::new(),
            instructions: HashSet::new(),
            block_of: HashMap::new(),
            work: VecDeque::new(),
        }
    }

    pub fn contains(&self, handle: Handle) -> bool {
        self.instructions.contains(&handle)
    }

    /// The block that starts with an instruction, or the empty one before it if it can throw.
    pub fn block_at(&mut self, handle: Handle, handlers: &HandlerMap) -> BlockId {
        if let Some(block) = self.block_of.get(&handle) {
            return *block;
        }
        let block = self.cfg.allocate();
        self.block_of.insert(handle, block);
        self.cfg.block_mut(block).catches = handlers.catch_type(handle);
        self.work.push_back((handle, block));
        block
    }

    fn explore(&mut self, source: BlockId, target: Handle, kind: EdgeKind, progress: &Progress) {
        if progress.used.contains(&target) && !self.contains(target) {
            self.escapes.entry(source).or_default().push(Escape { target, kind });
        } else {
            let block = self.block_at(target, progress.handlers);
            self.cfg.add_edge(source, block, kind);
        }
    }

    pub fn build(&mut self, progress: &mut Progress) -> Result<(), CfgError> {
        self.explore(ENTRY, self.start, EdgeKind::Start, progress);
        while let Some((handle, block)) = self.work.pop_front() {
            let mut block = block;
            if can_throw(&self.cfg.code, handle)? {
                self.add_exception_edges(block, handle, progress);
                let body = self.cfg.allocate();
                self.cfg.add_edge(block, body, EdgeKind::FallThrough);
                block = body;
            }
            self.fill(block, handle, progress)?;
        }
        Ok(())
    }

    fn fill(
        &mut self,
        block: BlockId,
        mut handle: Handle,
        progress: &mut Progress,
    ) -> Result<(), CfgError> {
        let code = self.cfg.code.clone();
        loop {
            self.cfg.block_mut(block).append(handle);
            if !progress.used.insert(handle) {
                return Err(CfgError(format!(
                    "Instruction {} visited in multiple subroutines",
                    code.describe(handle)
                )));
            }
            self.instructions.insert(handle);
            if self.end_block(block, handle, progress) {
                return Ok(());
            }
            let Some(next) = code.next(handle) else {
                return Err(CfgError(format!(
                    "Control falls off end of method: {}",
                    code.describe(handle)
                )));
            };
            if code.is_jumped_to(next) || can_throw(&code, next)? {
                self.explore(block, next, EdgeKind::FallThrough, progress);
                return Ok(());
            }
            handle = next;
        }
    }

    /// Adds the edges of an instruction that ends its block; false for any other.
    fn end_block(&mut self, block: BlockId, handle: Handle, progress: &mut Progress) -> bool {
        let code = self.cfg.code.clone();
        let instruction = code.instruction(handle);
        // TODO: the original fails on a `jsr` or `if` at the very end of a method.
        let next = code.next(handle);
        if instruction.is_jsr() {
            progress.called.extend(instruction.target());
            if let Some(next) = next {
                self.explore(block, next, EdgeKind::Jsr, progress);
            }
        } else if instruction.opcode == op::RET {
            self.cfg.add_edge(block, EXIT, EdgeKind::Ret);
        } else if instruction.opcode == op::ATHROW {
            self.add_exception_edges(block, handle, progress);
        } else if is_system_exit(instruction) {
            self.exiting.insert(block);
        } else if instruction.is_return() {
            self.returning.insert(block);
        } else if let super::instruction::Operand::Switch { default, cases } = &instruction.operand
        {
            for case in cases {
                self.explore(block, case.target, EdgeKind::Switch, progress);
            }
            self.explore(block, *default, EdgeKind::SwitchDefault, progress);
        } else if let Some(target) = instruction.target() {
            let kind = if instruction.is_if() { EdgeKind::IfCmp } else { EdgeKind::Goto };
            self.explore(block, target, kind, progress);
            if let (true, Some(next)) = (instruction.is_if(), next) {
                self.explore(block, next, EdgeKind::FallThrough, progress);
            }
        } else {
            return false;
        }
        true
    }

    fn add_exception_edges(&mut self, block: BlockId, thrower: Handle, progress: &Progress) {
        self.cfg.block_mut(block).thrower = Some(thrower);
        let handlers = progress.handlers;
        for handler in handlers.around(thrower) {
            self.explore(block, handler.handler, EdgeKind::HandledException, progress);
        }
        if !handlers.around(thrower).any(super::handlers::catches_all) {
            self.throwing.insert(block);
        }
    }
}

fn is_system_exit(instruction: &super::instruction::Instruction) -> bool {
    instruction.opcode == op::INVOKESTATIC
        && instruction.member().is_some_and(|called| {
            called.class == "java/lang/System"
                && called.name == "exit"
                && called.descriptor == "(I)V"
        })
}
