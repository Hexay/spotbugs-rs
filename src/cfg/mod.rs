//! Control flow graphs of methods: a port of `BetterCFGBuilder2`.

mod describe;
mod graph;
mod handlers;
mod inline;
mod instruction;
mod loadable;
mod locations;
mod method_code;
mod print;
mod prune;
mod search;
mod simplify;
mod subroutine;
mod null_checks;
mod throwers;

use std::collections::HashSet;
use std::rc::Rc;

use crate::types::Type;
use handlers::HandlerMap;
use inline::Inliner;
use subroutine::{Progress, Subroutine};

pub use graph::{
    Block, BlockId, CatchType, Cfg, Edge, EdgeId, EdgeKey, EdgeKind, Location, ENTRY, EXIT,
};
pub use instruction::{Case, Handle, Instruction, InvalidCode, Operand, NONNULL2Z, NULL2Z};
pub use loadable::Loadable;
pub use method_code::{Handler, MethodCode};
pub use print::{print, Annotate};
pub use search::{DepthFirstSearch, Direction};
pub use simplify::simplify;

/// The message of a `CFGBuilderException`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CfgError(pub String);

/// Builds the graph of a simplified method. `merge` gives the type of what either of two handlers
/// catches that start with the same instruction.
pub fn build(
    code: Rc<MethodCode>,
    merge: impl FnMut(&Type, &Type) -> Type,
) -> Result<Cfg, CfgError> {
    let handlers = HandlerMap::new(&code, merge);
    let mut progress = Progress { handlers: &handlers, used: HashSet::new(), called: Vec::new() };
    let mut subroutines = vec![Subroutine::new(0, Cfg::new(code.clone()))];
    let mut built = 0;
    while built < subroutines.len() {
        subroutines[built].build(&mut progress)?;
        built += 1;
        for target in progress.called.drain(..) {
            if subroutines.iter().skip(1).all(|known| known.start != target) {
                subroutines.push(Subroutine::new(target, Cfg::new(code.clone())));
            }
        }
    }
    let mut cfg = Inliner { result: Cfg::new(code), subroutines, handlers: &handlers }.run()?;
    // Gives the analyses a location for the entry of the method.
    let entry = cfg.code.entry();
    cfg.block_mut(ENTRY).append(entry);
    Ok(cfg)
}
