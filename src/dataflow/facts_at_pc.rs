//! Ports of the lookups by bytecode position in `FrameDataflowAnalysis`.

use super::{Analysis, Dataflow, Result};
use crate::cfg::{EdgeKind, Location};

/// An analysis whose facts can be merged apart from any edge.
pub trait FrameAnalysis: Analysis {
    /// `mergeInto`
    fn merge_into(&self, fact: Self::Fact, result: &mut Self::Fact);
}

impl<A: FrameAnalysis> Dataflow<A> {
    /// `getFactAtPC`
    pub fn at_pc(&self, pc: i32) -> Result<A::Fact> {
        let mut result = self.analysis.top();
        for location in self.locations_at(pc) {
            self.merge_valid(self.at(location)?, &mut result);
        }
        Ok(result)
    }

    /// `getFactBeforeExceptionCheck`: before the block in which the instruction throws.
    pub fn before_exception_check(&self, pc: i32) -> Result<A::Fact> {
        let cfg = self.cfg();
        let mut result = self.analysis.top();
        for location in self.locations_at(pc) {
            let is_first = cfg.block(location.block).first() == Some(location.handle);
            let thrower = Some(location.block)
                .filter(|_| is_first)
                .and_then(|block| cfg.predecessor(block, EdgeKind::FallThrough))
                .filter(|block| cfg.block(*block).thrower.is_some());
            match thrower {
                Some(thrower) => {
                    for edge in cfg.incoming(thrower) {
                        self.merge_valid(self.on_edge(*edge)?, &mut result);
                    }
                }
                None => self.merge_valid(self.at(location)?, &mut result),
            }
        }
        Ok(result)
    }

    fn merge_valid(&self, fact: A::Fact, result: &mut A::Fact) {
        if self.analysis.is_valid(&fact) {
            self.analysis.merge_into(fact, result);
        }
    }

    fn locations_at(&self, pc: i32) -> impl Iterator<Item = Location> + '_ {
        let cfg = self.cfg();
        cfg.locations().filter(move |location| cfg.code.position(location.handle) == pc)
    }
}
