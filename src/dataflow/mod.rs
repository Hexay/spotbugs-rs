//! Iterative dataflow analysis: a port of `Dataflow` and `AbstractDataflowAnalysis`.
//!
//! The order in which blocks are visited and the conditions for skipping one are those of the
//! original, because some of its analyses give different results in a different order.

mod analysis;
mod call_lists;
mod constants;
mod dereferences;
mod dominators;
mod effort;
mod facts_at_pc;
mod frame;
mod live_stores;
mod loaded_fields;
mod locks;
mod merge_types;
mod method;
mod null_values;
mod obligations;
mod prune;
mod required_uses;
mod resource_values;
mod return_path_types;
mod return_paths;
mod stack_moves;
mod type_frames;
mod type_qualifiers;
mod value_numbers;

use std::rc::Rc;

use crate::bugs::method_source_form;
use crate::cfg::{Annotate, BlockId, Cfg, DepthFirstSearch, Direction, EdgeId, Location};

pub use analysis::{transfer_instructions, Analysis, AnalysisError, Result};
pub use call_lists::CallLists;
pub use constants::Constants;
pub use dereferences::{DerefSet, Dereferences, Locations};
pub use dominators::Dominators;
pub use effort::Effort;
pub use facts_at_pc::FrameAnalysis;
pub use frame::{Frame, FrameState};
pub use live_stores::LiveStores;
pub use loaded_fields::{field_use, find_field};
pub use locks::{LockChecker, LockSet, Locks};
pub use merge_types::merge_types;
pub use method::{is_huge, Knowledge, MethodAnalyses};
pub use null_values::{
    arguments, called_method, is_assertion, method_of, returned_by, Decision, NullFrame, NullValue,
    NullValues, ValueSet,
};
pub use obligations::{Counts, OpenObligations, OpenState, OpenStates};
pub use required_uses::{RequiredUse, RequiredUses};
pub use resource_values::{Resource, ResourceFrame, ResourceStatus, ResourceValues};
pub use return_path_types::ReturnPathTypes;
pub use return_paths::{ReturnPath, ReturnPaths};
pub use type_frames::{
    has_parameters_of_map, type_of_field, TypeFrame, TypeFrames, Typed, WRAPPERS,
};
pub use type_qualifiers::{
    FlowEnd, FlowEndKind, FlowValue, QualifiedMethod, QualifiedValues, QualifierDataflow,
    QualifierFacts, QualifierFlow,
};
pub use value_numbers::{Load, ValueFrame, ValueNumber, ValueNumbering};

const MAX_ITERATIONS: usize = 97 + 9;

/// An analysis with its results.
pub struct Dataflow<A: Analysis> {
    pub analysis: A,
    pub iterations: usize,
    starts: Vec<A::Fact>,
    results: Vec<A::Fact>,
}

impl<A: Analysis> Dataflow<A> {
    /// `search` goes forwards whatever the direction of the analysis.
    pub fn run(analysis: A, search: &DepthFirstSearch) -> Result<Self> {
        let all_top = || (0..analysis.cfg().block_count()).map(|_| analysis.top()).collect();
        let mut results: Vec<_> = all_top();
        if let Ok(fact) = analysis.entry_fact() {
            results[analysis.direction().start()] = fact;
        }
        let starts = all_top();
        let mut this = Self { analysis, iterations: 0, starts, results };
        this.execute(search)?;
        Ok(this)
    }

    fn execute(&mut self, search: &DepthFirstSearch) -> Result<()> {
        let cfg = self.analysis.cfg().clone();
        let direction = self.analysis.direction();
        // Negative if the first block comes before the second one.
        let compare = |a: BlockId, b: BlockId| match direction {
            Direction::Forward => search.finish_time(b) - search.finish_time(a),
            Direction::Backward => search.finish_time(a) - search.finish_time(b),
        };
        let mut order: Vec<BlockId> = cfg.blocks().collect();
        order.sort_by(|a, b| compare(*a, *b).cmp(&0));
        let backwards: Vec<BlockId> = cfg.blocks().rev().collect();
        let mut clock = Clock::new(cfg.block_count(), self.analysis.skips_unchanged());

        loop {
            let mut has_changed = false;
            let mut saw_back_edge = false;
            self.iterations += 1;
            // TODO: the original prints a trace once there were 97 iterations.
            if self.iterations >= MAX_ITERATIONS {
                let code = &cfg.code;
                return Err(AnalysisError::Failed(format!(
                    "Too many iterations ({}) in dataflow when analyzing {}",
                    self.iterations,
                    method_source_form(&code.class, &code.name, &code.descriptor)
                )));
            }
            self.analysis.start_iteration();
            let is_program_order = direction == Direction::Backward
                && self.iterations > 3
                && self.iterations.is_multiple_of(2);
            for block in if is_program_order { &backwards } else { &order } {
                let block = *block;
                if block == direction.start() {
                    self.starts[block] = self.analysis.entry_fact()?;
                } else {
                    let arriving = direction.arriving(&cfg, block);
                    let mut must_compute = false;
                    let mut valid_count = 0;
                    for edge in arriving {
                        if must_compute && saw_back_edge {
                            continue;
                        }
                        let origin = direction.origin(&cfg, *edge);
                        saw_back_edge |= compare(block, origin) < 0;
                        if !self.analysis.is_top(&self.results[origin]) {
                            valid_count += 1;
                            must_compute |= clock.is_newer(origin, block);
                        }
                    }
                    if valid_count > 0 && !must_compute {
                        continue;
                    }
                    let start = &mut self.starts[block];
                    self.analysis.make_top(start);
                    for edge in arriving {
                        let mut fact = self.results[direction.origin(&cfg, *edge)].clone();
                        self.analysis.transfer_edge(*edge, &mut fact)?;
                        self.analysis.meet(fact, *edge, start, arriving.len() == 1)?;
                    }
                    clock.set_start(block, arriving.is_empty());
                }
                let result = self.analysis.transfer(block, None, &self.starts[block])?;
                let old = &self.results[block];
                let is_same = match self.analysis.is_top(old) {
                    true => self.analysis.is_top(&result),
                    false => self.analysis.is_same(&result, old),
                };
                if !is_same {
                    has_changed = true;
                    clock.tick(block);
                }
                self.results[block] = result;
            }
            if !has_changed || !saw_back_edge {
                return Ok(());
            }
        }
    }

    pub fn cfg(&self) -> &Rc<Cfg> {
        self.analysis.cfg()
    }

    /// In the direction of the analysis.
    pub fn start(&self, block: BlockId) -> &A::Fact {
        &self.starts[block]
    }

    pub fn result(&self, block: BlockId) -> &A::Fact {
        &self.results[block]
    }

    /// Before an instruction in the direction of the analysis.
    pub fn at(&self, location: Location) -> Result<A::Fact> {
        if let Some(fact) = self.analysis.recorded_before(location) {
            return Ok(fact);
        }
        let start = &self.starts[location.block];
        self.analysis.transfer(location.block, Some(location.handle), start)
    }

    pub fn after(&self, location: Location) -> Result<A::Fact> {
        if let Some(fact) = self.analysis.recorded_after(location) {
            return Ok(fact);
        }
        let Location { handle, block } = location;
        let range = self.cfg().block(block);
        let (last, next) = match self.analysis.direction() {
            Direction::Forward => (range.last(), handle + 1),
            Direction::Backward => (range.first(), handle.wrapping_sub(1)),
        };
        if last == Some(handle) {
            return Ok(self.results[block].clone());
        }
        self.at(Location { handle: next, block })
    }

    pub fn on_edge(&self, edge: EdgeId) -> Result<A::Fact> {
        let origin = self.analysis.direction().origin(self.cfg(), edge);
        let mut fact = self.results[origin].clone();
        self.analysis.transfer_edge(edge, &mut fact)?;
        let mut result = self.analysis.top();
        self.analysis.meet(fact, edge, &mut result, true)?;
        Ok(result)
    }
}

/// When facts changed, counted in changes.
struct Clock {
    is_used: bool,
    now: usize,
    starts: Vec<usize>,
    results: Vec<usize>,
}

impl Clock {
    fn new(count: usize, is_used: bool) -> Self {
        Self { is_used, now: 0, starts: vec![0; count], results: vec![0; count] }
    }

    fn is_newer(&self, result_of: BlockId, start_of: BlockId) -> bool {
        !self.is_used || self.results[result_of] >= self.starts[start_of]
    }

    fn set_start(&mut self, block: BlockId, has_no_origin: bool) {
        self.starts[block] = if has_no_origin { 0 } else { self.now };
    }

    fn tick(&mut self, block: BlockId) {
        self.now += 1;
        self.results[block] = self.now;
    }
}

/// `DataflowCFGPrinter`
impl<A: Analysis> Annotate for Dataflow<A> {
    fn direction(&self) -> Direction {
        self.analysis.direction()
    }

    fn at_block_start(&self, block: BlockId) -> String {
        format!(" {}", self.analysis.describe(self.start(block)))
    }

    fn at_block_end(&self, block: BlockId) -> String {
        format!(" {}", self.analysis.describe(self.result(block)))
    }

    fn at_instruction(&self, location: Location) -> String {
        // TODO: the original gives up on the class if this fails.
        self.at(location).map_or(String::new(), |fact| format!(" {}", self.analysis.describe(&fact)))
    }

    fn at_edge(&self, edge: EdgeId) -> String {
        self.on_edge(edge).map_or(String::new(), |fact| format!(" {}", self.analysis.describe(&fact)))
    }
}
