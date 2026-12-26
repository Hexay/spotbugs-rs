//! Whether the only instance of a class is created when it is first needed.

use crate::analysis::{FoundField, MemberId};
use crate::cfg::{BlockId, Cfg};
use crate::classfile::instructions::op;
use crate::dataflow::{Load, Result};
use crate::detect::context::ClassContext;
use crate::detect::method_context::MethodContext;

/// How many blocks before the store may matter.
const DEPTH: usize = 3;

/// Whether the field is known to be null before a new object is stored in it.
// TODO: log errors other than skipped methods.
pub fn is_lazy_store(method: &MethodContext, field: &FoundField, pc: i32) -> Result<bool> {
    let analyses = method.analyses()?;
    let (numbers, nulls) = (analyses.value_numbers()?, analyses.null_values()?);
    // TODO: merge the facts if a subroutine is inlined several times.
    let mut stores = analyses.cfg.locations();
    let Some(at) = stores.find(|at| analyses.cfg.code.position(at.handle) == pc) else {
        return Ok(false);
    };
    let load = Load { reference: None, field: field.clone().into() };
    let (numbers, nulls) = (numbers.at(at)?, nulls.at(at)?);
    let loaded = numbers.loads.get(&load).into_iter().flatten();
    let mut known = loaded.filter_map(|value| nulls.known_value(*value));
    Ok(known.any(|value| value.is_null()))
}

/// `isMergedConstructorAndFieldStore`: for `field = field == null ? new Singleton() : field`.
pub fn merges_creation_and_reload(
    method: &MethodContext,
    field: &MemberId,
    pc: i32,
) -> Result<bool> {
    let analyses = method.analyses()?;
    let cfg = &analyses.cfg;
    let class = method.class;
    let creates = |block| {
        contains(cfg, block, op::INVOKESPECIAL, |called| {
            called.name == "<init>" && called.class == class.class.name
        })
    };
    let reloads = |block| contains(cfg, block, op::GETSTATIC, |loaded| is_field(class, loaded, field));
    let stores = cfg.locations().filter(|at| cfg.code.position(at.handle) == pc);
    let mut merges = stores.map(|at| cfg.incoming(at.block)).filter(|edges| edges.len() > 1);
    Ok(merges.any(|edges| {
        let comes_from = |is_wanted: &dyn Fn(BlockId) -> bool| {
            edges.iter().any(|edge| is_reached(cfg, cfg.edge(*edge).source, is_wanted, DEPTH))
        };
        comes_from(&creates) && comes_from(&reloads)
    }))
}

/// Looks at the block and, through short ones, at those before it.
fn is_reached(
    cfg: &Cfg,
    block: BlockId,
    is_wanted: &dyn Fn(BlockId) -> bool,
    depth: usize,
) -> bool {
    is_wanted(block)
        || depth > 0
            && cfg.block(block).handles().len() <= 2
            && cfg
                .incoming(block)
                .iter()
                .any(|edge| is_reached(cfg, cfg.edge(*edge).source, is_wanted, depth - 1))
}

fn contains(cfg: &Cfg, block: BlockId, opcode: u8, is_wanted: impl Fn(&MemberId) -> bool) -> bool {
    cfg.block(block).handles().any(|handle| {
        let instruction = cfg.code.instruction(handle);
        instruction.opcode == opcode && instruction.member().is_some_and(|member| is_wanted(member))
    })
}

fn is_field(class: &ClassContext, loaded: &MemberId, field: &MemberId) -> bool {
    let found = class.shared.classes.find_field(loaded.as_ref(), true);
    found.is_some_and(|found| *found.id == *field)
}
