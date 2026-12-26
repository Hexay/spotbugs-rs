//! The control flow graph. Blocks and edges are numbered in order of creation, and the numbers
//! stay the same when others are removed.

use std::rc::Rc;

use super::instruction::Handle;
use super::method_code::MethodCode;
use crate::classfile::instructions::op;
use crate::types::Type;

pub type BlockId = usize;
pub type EdgeId = usize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EdgeKind {
    FallThrough,
    IfCmp,
    Switch,
    SwitchDefault,
    Jsr,
    Ret,
    Goto,
    Return,
    UnhandledException,
    HandledException,
    Start,
    Exit,
}

impl EdgeKind {
    pub fn is_exception(self) -> bool {
        matches!(self, Self::UnhandledException | Self::HandledException)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::FallThrough => "FALL_THROUGH",
            Self::IfCmp => "IFCMP",
            Self::Switch => "SWITCH",
            Self::SwitchDefault => "SWITCH_DEFAULT",
            Self::Jsr => "JSR",
            Self::Ret => "RET",
            Self::Goto => "GOTO",
            Self::Return => "RETURN",
            Self::UnhandledException => "UNHANDLED_EXCEPTION",
            Self::HandledException => "HANDLED_EXCEPTION",
            Self::Start => "START",
            Self::Exit => "EXIT_EDGE",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Edge {
    pub source: BlockId,
    pub target: BlockId,
    pub kind: EdgeKind,
    /// Set by pruning: what the exceptions on this edge may be.
    pub has_checked_exceptions: bool,
    pub has_explicit_exceptions: bool,
}

/// Edges with the same key are equal in the original.
pub type EdgeKey = (BlockId, BlockId, EdgeKind);

impl Edge {
    pub fn key(&self) -> EdgeKey {
        (self.source, self.target, self.kind)
    }
}

/// What the handler that starts with a block catches; `None` is everything.
pub type CatchType = Option<Type>;

#[derive(Debug, Clone, Default)]
pub struct Block {
    /// First and last instruction.
    pub range: Option<(Handle, Handle)>,
    /// The instruction whose exceptions are thrown in this block. The block is empty then and comes
    /// before the instruction. For `athrow` there is such a block, and its own block counts too.
    pub thrower: Option<Handle>,
    pub catches: Option<CatchType>,
    pub is_in_jsr: bool,
    incoming: Vec<EdgeId>,
    outgoing: Vec<EdgeId>,
    is_removed: bool,
}

/// An instruction in a block. Subroutines are inlined, so there can be several blocks with the
/// same instruction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Location {
    pub handle: Handle,
    pub block: BlockId,
}

#[derive(Debug, Clone)]
pub struct Cfg {
    pub code: Rc<MethodCode>,
    blocks: Vec<Block>,
    edges: Vec<Edge>,
    live_edges: Vec<EdgeId>,
    removed_edges: Vec<EdgeId>,
    /// A call that never returns was found, but an override of the method might.
    pub found_inexact_throwers: bool,
}

pub const ENTRY: BlockId = 0;
pub const EXIT: BlockId = 1;

impl Block {
    pub fn handles(&self) -> std::ops::Range<Handle> {
        self.range.map_or(0..0, |(first, last)| first..last + 1)
    }

    pub fn first(&self) -> Option<Handle> {
        self.range.map(|(first, _)| first)
    }

    pub fn last(&self) -> Option<Handle> {
        self.range.map(|(_, last)| last)
    }

    pub fn contains(&self, handle: Handle) -> bool {
        self.handles().contains(&handle)
    }

    pub fn is_handler(&self) -> bool {
        self.catches.is_some()
    }

    pub(super) fn append(&mut self, handle: Handle) {
        self.range = Some((self.first().unwrap_or(handle), handle));
    }
}

impl Cfg {
    /// With an entry and an exit block.
    pub(super) fn new(code: Rc<MethodCode>) -> Self {
        Self {
            code,
            blocks: vec![Block::default(), Block::default()],
            edges: Vec::new(),
            live_edges: Vec::new(),
            removed_edges: Vec::new(),
            found_inexact_throwers: false,
        }
    }

    pub(super) fn allocate(&mut self) -> BlockId {
        self.blocks.push(Block::default());
        self.blocks.len() - 1
    }

    pub(super) fn add_edge(&mut self, source: BlockId, target: BlockId, kind: EdgeKind) {
        let id = self.edges.len();
        self.edges.push(Edge {
            source,
            target,
            kind,
            has_checked_exceptions: false,
            has_explicit_exceptions: false,
        });
        self.live_edges.push(id);
        self.blocks[source].outgoing.push(id);
        self.blocks[target].incoming.push(id);
    }

    /// One more than the largest block number.
    pub fn block_count(&self) -> usize {
        self.blocks.len()
    }

    pub fn edge_count(&self) -> usize {
        self.edges.len()
    }

    pub fn blocks(&self) -> impl DoubleEndedIterator<Item = BlockId> + '_ {
        (0..self.blocks.len()).filter(|id| !self.blocks[*id].is_removed)
    }

    pub fn edges(&self) -> impl Iterator<Item = EdgeId> + '_ {
        self.live_edges.iter().copied()
    }

    pub fn block(&self, id: BlockId) -> &Block {
        &self.blocks[id]
    }

    pub(super) fn block_mut(&mut self, id: BlockId) -> &mut Block {
        &mut self.blocks[id]
    }

    pub fn edge(&self, id: EdgeId) -> &Edge {
        &self.edges[id]
    }

    pub(crate) fn edge_mut(&mut self, id: EdgeId) -> &mut Edge {
        &mut self.edges[id]
    }

    pub fn incoming(&self, block: BlockId) -> &[EdgeId] {
        &self.blocks[block].incoming
    }

    pub fn outgoing(&self, block: BlockId) -> &[EdgeId] {
        &self.blocks[block].outgoing
    }

    pub fn outgoing_of_kind(&self, block: BlockId, kind: EdgeKind) -> Option<EdgeId> {
        self.outgoing(block).iter().copied().find(|id| self.edges[*id].kind == kind)
    }

    pub fn successor(&self, block: BlockId, kind: EdgeKind) -> Option<BlockId> {
        self.outgoing_of_kind(block, kind).map(|id| self.edges[id].target)
    }

    pub fn predecessor(&self, block: BlockId, kind: EdgeKind) -> Option<BlockId> {
        let id = self.incoming(block).iter().find(|id| self.edges[**id].kind == kind)?;
        Some(self.edges[*id].source)
    }

    /// Of several equal edges, the first one is removed, whichever was meant.
    pub(crate) fn remove_edge(&mut self, id: EdgeId) {
        let key @ (source, target, _) = self.edges[id].key();
        let edges = &self.edges;
        let is_equal = |other: &EdgeId| edges[*other].key() == key;
        remove_first(&mut self.live_edges, is_equal);
        remove_first(&mut self.blocks[source].outgoing, is_equal);
        remove_first(&mut self.blocks[target].incoming, is_equal);
        self.removed_edges.push(id);
    }

    pub(crate) fn remove_block(&mut self, id: BlockId) {
        self.blocks[id].is_removed = true;
        for edge in self.incoming(id).to_vec() {
            self.remove_edge(edge);
        }
        for edge in self.outgoing(id).to_vec() {
            self.remove_edge(edge);
        }
    }

    /// In block order, like `locationIterator`.
    pub fn locations(&self) -> impl Iterator<Item = Location> + '_ {
        self.blocks().flat_map(|block| {
            self.blocks[block].handles().map(move |handle| Location { handle, block })
        })
    }

    pub fn locations_of(&self, handle: Handle) -> impl Iterator<Item = Location> + '_ {
        self.locations().filter(move |location| location.handle == handle)
    }

    /// The instruction that throws what is on an exception edge.
    pub fn thrower_location(&self, edge: EdgeId) -> Option<Location> {
        let source = self.edges[edge].source;
        let handle = self.blocks[source].thrower?;
        if self.code.instruction(handle).opcode == op::ATHROW {
            return Some(Location { handle, block: source });
        }
        self.next_or_removed(source).map(|block| Location { handle, block })
    }

    /// Where the fall-through edge of a block leads, even if it was removed.
    pub fn next_or_removed(&self, source: BlockId) -> Option<BlockId> {
        self.successor(source, EdgeKind::FallThrough).or_else(|| {
            let mut removed = self.removed_edges.iter().map(|id| &self.edges[*id]);
            let edge = removed.find(|e| e.kind == EdgeKind::FallThrough && e.source == source)?;
            Some(edge.target)
        })
    }

    pub fn is_static(&self) -> bool {
        self.code.is_static
    }
}

fn remove_first(list: &mut Vec<EdgeId>, matches: impl Fn(&EdgeId) -> bool) {
    if let Some(index) = list.iter().position(matches) {
        list.remove(index);
    }
}
