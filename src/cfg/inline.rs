//! Copies all subroutines of a method into one graph, a `jsr` subroutine once for each call.

use std::collections::{HashMap, VecDeque};

use super::graph::{BlockId, Cfg, EdgeKind, ENTRY, EXIT};
use super::handlers::HandlerMap;
use super::instruction::Handle;
use super::subroutine::Subroutine;
use super::CfgError;

/// A subroutine that is being copied.
struct Context {
    subroutine: usize,
    block_map: HashMap<BlockId, BlockId>,
    work: VecDeque<BlockId>,
}

pub(super) struct Inliner<'a> {
    pub result: Cfg,
    pub subroutines: Vec<Subroutine>,
    pub handlers: &'a HandlerMap,
}

impl Context {
    fn new(subroutine: usize) -> Self {
        Self { subroutine, block_map: HashMap::new(), work: VecDeque::new() }
    }

    fn block(&mut self, block: BlockId, result: &mut Cfg) -> BlockId {
        *self.block_map.entry(block).or_insert_with(|| {
            self.work.push_back(block);
            result.allocate()
        })
    }
}

impl Inliner<'_> {
    /// The first subroutine is the method itself.
    pub fn run(mut self) -> Result<Cfg, CfgError> {
        let mut root = Context::new(0);
        root.block_map.extend([(ENTRY, ENTRY), (EXIT, EXIT)]);
        let start = self.start_block(0);
        let start = root.block(start, &mut self.result);
        self.result.add_edge(ENTRY, start, EdgeKind::Start);
        self.inline(&mut vec![root])?;
        Ok(self.result)
    }

    fn start_block(&mut self, subroutine: usize) -> BlockId {
        let start = self.subroutines[subroutine].start;
        self.subroutines[subroutine].block_at(start, self.handlers)
    }

    /// Copies the last one of the contexts; the others are its callers.
    fn inline(&mut self, contexts: &mut Vec<Context>) -> Result<(), CfgError> {
        let current = contexts.len() - 1;
        let index = contexts[current].subroutine;
        if contexts[..current].iter().any(|caller| caller.subroutine == index) {
            return Err(CfgError("JSR recursion detected!".to_owned()));
        }
        while let Some(block) = contexts[current].work.pop_front() {
            let copy = contexts[current].block(block, &mut self.result);
            let original = self.subroutines[index].cfg.block(block).clone();
            let new = self.result.block_mut(copy);
            new.is_in_jsr = current > 0;
            // The blocks after calls of the same subroutine are different, but one block can come
            // after it several times and gets the instructions again.
            new.range = original.range;
            new.thrower = original.thrower;
            new.catches = original.catches.clone();

            for edge in self.subroutines[index].cfg.outgoing(block).to_vec() {
                let edge = self.subroutines[index].cfg.edge(edge).clone();
                if edge.kind == EdgeKind::Jsr {
                    self.inline_call(contexts, copy, original.last())?;
                } else {
                    let target = contexts[current].block(edge.target, &mut self.result);
                    self.result.add_edge(copy, target, edge.kind);
                }
            }
            self.add_escapes(contexts, block, copy)?;

            let subroutine = &self.subroutines[index];
            for (blocks, kind) in [
                (&subroutine.returning, EdgeKind::Return),
                (&subroutine.exiting, EdgeKind::Exit),
                (&subroutine.throwing, EdgeKind::UnhandledException),
            ] {
                if blocks.contains(&block) {
                    self.result.add_edge(copy, EXIT, kind);
                }
            }
        }
        Ok(())
    }

    fn inline_call(
        &mut self,
        contexts: &mut Vec<Context>,
        source: BlockId,
        jsr: Option<Handle>,
    ) -> Result<(), CfgError> {
        let code = self.result.code.clone();
        let find = |handle: Handle| {
            let target = code.instruction(handle).target()?;
            // The method itself is not a target even if a `jsr` goes to its first instruction.
            let called = self.subroutines.iter().skip(1).position(|s| s.start == target)?;
            Some((called + 1, code.next(handle)?))
        };
        let (called, next) = jsr.and_then(find).ok_or_else(|| CfgError("lost jsr".to_owned()))?;
        let current = contexts.len() - 1;
        let caller = contexts[current].subroutine;

        let mut context = Context::new(called);
        let start = self.start_block(called);
        let start = context.block(start, &mut self.result);
        self.result.add_edge(source, start, EdgeKind::Goto);

        let after = self.subroutines[caller].block_at(next, self.handlers);
        let after = contexts[current].block(after, &mut self.result);
        context.block_map.insert(EXIT, after);
        contexts.push(context);
        self.inline(contexts)?;
        contexts.pop();
        Ok(())
    }

    fn add_escapes(
        &mut self,
        contexts: &mut [Context],
        block: BlockId,
        copy: BlockId,
    ) -> Result<(), CfgError> {
        let current = contexts.len() - 1;
        let index = contexts[current].subroutine;
        let Some(escapes) = self.subroutines[index].escapes.remove(&block) else { return Ok(()) };
        for escape in &escapes {
            let owner = contexts[..current]
                .iter_mut()
                .rev()
                .find(|caller| self.subroutines[caller.subroutine].contains(escape.target));
            let Some(owner) = owner else {
                let code = &self.result.code;
                return Err(CfgError(format!(
                    "Unknown caller for escape target {} referenced by {}",
                    code.describe(escape.target),
                    code.describe(self.subroutines[index].start)
                )));
            };
            let target =
                self.subroutines[owner.subroutine].block_at(escape.target, self.handlers);
            let target = owner.block(target, &mut self.result);
            self.result.add_edge(copy, target, escape.kind);
        }
        self.subroutines[index].escapes.insert(block, escapes);
        Ok(())
    }
}
