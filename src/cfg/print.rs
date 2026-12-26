//! Port of `CFGPrinter`.

use std::fmt::{self, Display, Write};

use super::graph::{BlockId, Cfg, EdgeId, EdgeKind, Location};
use super::search::Direction;

/// What to print next to the parts of a graph.
pub trait Annotate {
    fn direction(&self) -> Direction;
    fn at_block_start(&self, block: BlockId) -> String;
    fn at_block_end(&self, block: BlockId) -> String;
    fn at_instruction(&self, location: Location) -> String;
    fn at_edge(&self, edge: EdgeId) -> String;
}

pub fn print(cfg: &Cfg, notes: &impl Annotate, out: &mut impl Write) -> fmt::Result {
    let is_forward = notes.direction() == Direction::Forward;
    for id in cfg.blocks() {
        let block = cfg.block(id);
        let mark = if block.thrower.is_some() { " [EXCEPTION THROWER]" } else { "" };
        writeln!(out, "\nBASIC BLOCK: {id}{mark}{}", notes.at_block_start(id))?;
        if let Some(thrower) = block.thrower {
            writeln!(out, "  Exception thrower: {}", cfg.code.describe(thrower))?;
        }
        match &block.catches {
            Some(Some(caught)) => writeln!(out, "\tCATCHES {caught}")?,
            Some(None) => writeln!(out, "\tCATCHES null")?,
            None => {}
        }
        let mut handles: Vec<_> = block.handles().collect();
        if !is_forward {
            handles.reverse();
        }
        for handle in handles {
            let note = notes.at_instruction(Location { handle, block: id });
            writeln!(out, "{}{note}", cfg.code.describe(handle))?;
        }
        writeln!(out, "END{}", notes.at_block_end(id))?;
        for edge in notes.direction().leaving(cfg, id) {
            let text = EdgeText { cfg, edge: *edge, is_forward };
            writeln!(out, "  {text} {}", notes.at_edge(*edge))?;
        }
    }
    Ok(())
}

struct EdgeText<'a> {
    cfg: &'a Cfg,
    edge: EdgeId,
    is_forward: bool,
}

impl Display for EdgeText<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self { cfg, edge: id, is_forward } = *self;
        let edge = cfg.edge(id);
        let position = |handle| cfg.code.position(handle);
        let (prefix, from, to) = match is_forward {
            true => ("", edge.source, edge.target),
            false => ("REVERSE_", edge.target, edge.source),
        };
        let kind = edge.kind.name();
        write!(f, "{prefix}EDGE({id}) type {kind} from block {from} to block {to}")?;

        let (source, target) = (cfg.block(edge.source), cfg.block(edge.target));
        let last = source.last().map(position);
        let (first, arrow) = match (target.first(), target.thrower) {
            (None, Some(thrower)) => (Some(position(thrower)), " => "),
            (first, _) => (first.map(position), " -> "),
        };
        match (last, first, source.thrower.map(position)) {
            (Some(last), Some(first), _) => write!(f, " [bytecode {last}{arrow}{first}]"),
            (_, _, Some(_)) if edge.kind == EdgeKind::FallThrough => {
                f.write_str(" [successful check]")
            }
            (_, Some(first), Some(thrower)) => {
                write!(f, " [failed check for {thrower} to {first}]")
            }
            (_, None, Some(thrower)) => write!(f, " [failed check for {thrower}]"),
            _ => Ok(()),
        }
    }
}
