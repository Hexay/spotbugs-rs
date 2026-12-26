//! Depth-first search over a graph, from the entry forwards or from the exit backwards.

use super::graph::{BlockId, Cfg, EdgeId, ENTRY, EXIT};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Forward,
    Backward,
}

/// Blocks that cannot be reached have no times, which count as 0.
#[derive(Debug, Clone)]
pub struct DepthFirstSearch {
    visited: Vec<bool>,
    discovery_times: Vec<i32>,
    finish_times: Vec<i32>,
    back_edges: Vec<bool>,
}

impl Direction {
    pub fn start(self) -> BlockId {
        match self {
            Self::Forward => ENTRY,
            Self::Backward => EXIT,
        }
    }

    /// The edges that lead on from a block in this direction.
    pub fn leaving(self, cfg: &Cfg, block: BlockId) -> &[EdgeId] {
        match self {
            Self::Forward => cfg.outgoing(block),
            Self::Backward => cfg.incoming(block),
        }
    }

    /// The edges that lead to a block in this direction.
    pub fn arriving(self, cfg: &Cfg, block: BlockId) -> &[EdgeId] {
        match self {
            Self::Forward => cfg.incoming(block),
            Self::Backward => cfg.outgoing(block),
        }
    }

    /// The block that an edge comes from in this direction.
    pub fn origin(self, cfg: &Cfg, edge: EdgeId) -> BlockId {
        match self {
            Self::Forward => cfg.edge(edge).source,
            Self::Backward => cfg.edge(edge).target,
        }
    }

    pub fn destination(self, cfg: &Cfg, edge: EdgeId) -> BlockId {
        match self {
            Self::Forward => cfg.edge(edge).target,
            Self::Backward => cfg.edge(edge).source,
        }
    }
}

impl DepthFirstSearch {
    pub fn new(cfg: &Cfg, direction: Direction) -> Self {
        let mut this = Self {
            visited: vec![false; cfg.block_count()],
            discovery_times: vec![0; cfg.block_count()],
            finish_times: vec![0; cfg.block_count()],
            back_edges: vec![false; cfg.edge_count()],
        };
        this.run(cfg, direction);
        this
    }

    fn run(&mut self, cfg: &Cfg, direction: Direction) {
        let mut time = 0;
        let mut tick = || {
            time += 1;
            time - 1
        };
        let mut is_open = vec![false; cfg.block_count()];
        // Blocks with the number of their edges that were followed.
        let mut stack = vec![(direction.start(), 0)];
        while let Some((block, followed)) = stack.last_mut() {
            let block = *block;
            if *followed == 0 && !self.visited[block] {
                self.visited[block] = true;
                is_open[block] = true;
                self.discovery_times[block] = tick();
            }
            let Some(edge) = direction.leaving(cfg, block).get(*followed) else {
                is_open[block] = false;
                self.finish_times[block] = tick();
                stack.pop();
                continue;
            };
            *followed += 1;
            let next = direction.destination(cfg, *edge);
            self.back_edges[*edge] = is_open[next];
            if !self.visited[next] {
                stack.push((next, 0));
            }
        }
    }

    pub fn is_visited(&self, block: BlockId) -> bool {
        self.visited[block]
    }

    pub fn is_back_edge(&self, edge: EdgeId) -> bool {
        self.back_edges[edge]
    }

    pub fn discovery_time(&self, block: BlockId) -> i32 {
        self.discovery_times[block]
    }

    pub fn finish_time(&self, block: BlockId) -> i32 {
        self.finish_times[block]
    }
}
