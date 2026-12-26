//! Orders of the instructions in a graph.

use super::graph::{Cfg, EdgeKind, Location};

impl Cfg {
    /// One location per position in the code, in that order; the first one of each.
    pub fn ordered_locations(&self) -> Vec<Location> {
        let mut locations: Vec<_> = self.locations().collect();
        locations.sort_by_key(|location| self.code.position(location.handle));
        locations.dedup_by_key(|location| self.code.position(location.handle));
        locations
    }

    /// `getPreviousLocation`: the same one if nothing falls through to it.
    pub fn previous_location(&self, at: Location) -> Location {
        if self.block(at.block).first() != Some(at.handle) {
            return Location { handle: at.handle - 1, ..at };
        }
        let mut block = at.block;
        while let Some(previous) = self.predecessor(block, EdgeKind::FallThrough) {
            if let Some(handle) = self.block(previous).last() {
                return Location { handle, block: previous };
            }
            block = previous;
        }
        at
    }
}
