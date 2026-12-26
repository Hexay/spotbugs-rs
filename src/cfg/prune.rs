//! The parts of `CFGFactory` that remove from a graph and only need the graph itself.

use super::graph::{BlockId, Cfg, EdgeId, EdgeKind};
use super::search::{DepthFirstSearch, Direction};
use crate::classfile::instructions::op;

impl Cfg {
    /// Assertions count as enabled. True if anything was removed.
    pub fn remove_disabled_assertions(&mut self) -> bool {
        let is_disabled = |id: &EdgeId| {
            let edge = self.edge(*id);
            let Some(last) = self.block(edge.source).last() else { return false };
            let Some(previous) = self.code.previous(last) else { return false };
            let test = self.code.instruction(previous);
            edge.kind == EdgeKind::IfCmp
                && self.code.instruction(last).opcode == op::IFNE
                && test.opcode == op::GETSTATIC
                && test.member().is_some_and(|field| {
                    field.name == "$assertionsDisabled" && field.descriptor == "Z"
                })
        };
        let disabled: Vec<_> = self.edges().filter(is_disabled).collect();
        for edge in &disabled {
            self.remove_edge(*edge);
        }
        !disabled.is_empty()
    }

    pub fn remove_unreachable(&mut self) {
        let search = DepthFirstSearch::new(self, Direction::Forward);
        let unreachable: Vec<BlockId> =
            self.blocks().filter(|block| !search.is_visited(*block)).collect();
        for block in unreachable {
            self.remove_block(block);
        }
    }
}
