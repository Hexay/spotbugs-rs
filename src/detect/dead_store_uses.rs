//! How often a method uses each of its local variables.

use super::method_context::MethodContext;
use crate::cfg::{Cfg, Instruction};
use crate::classfile::instructions::op;

#[derive(Clone, Default)]
pub struct Uses {
    pub stores: usize,
    pub loads: usize,
    pub increments: usize,
}

pub fn is_store(instruction: &Instruction) -> bool {
    instruction.is_store() || instruction.opcode == op::IINC
}

pub fn count_uses(method: &MethodContext, cfg: &Cfg, parameters: usize) -> Vec<Uses> {
    let mut uses = vec![Uses::default(); usize::from(method.code.max_locals).max(parameters)];
    for at in cfg.locations().filter(|at| !cfg.block(at.block).is_handler()) {
        let instruction = cfg.code.instruction(at.handle);
        let is_increment = instruction.opcode == op::IINC;
        let Some(local) = instruction.local() else { continue };
        let Some(uses) = uses.get_mut(usize::from(local)) else { continue };
        uses.stores += usize::from(is_store(instruction));
        uses.loads += usize::from(is_increment || instruction.is_load());
        uses.increments += usize::from(is_increment);
    }
    uses[..parameters].iter_mut().for_each(|uses| uses.stores += 1);
    uses
}
