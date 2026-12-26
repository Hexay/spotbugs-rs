//! Jumps and how far back they lead, for `InfiniteLoop`.

use crate::java::{JavaHash, JavaHashMap};
use crate::stack::ItemRef;

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Jump {
    pub from: i32,
    pub to: i32,
}

impl JavaHash for Jump {
    fn java_hash(&self) -> i32 {
        self.from.wrapping_mul(37).wrapping_add(self.to)
    }
}

#[derive(PartialEq, Eq)]
pub struct BackwardsBranch {
    pub jump: Jump,
    /// Variables that were last written before the target.
    pub invariant_registers: Vec<i32>,
    pub last_update_count: i32,
}

impl BackwardsBranch {
    /// Whether a value stays the same in the loop.
    pub fn keeps(&self, item: &ItemRef) -> bool {
        let item = item.borrow();
        match item.register {
            0.. => {
                self.invariant_registers.contains(&item.register)
                    || item.register >= self.last_update_count
            }
            _ => item.constant.is_some(),
        }
    }
}

impl JavaHash for BackwardsBranch {
    fn java_hash(&self) -> i32 {
        let add = |hash: i32, register: &i32| hash.wrapping_mul(31).wrapping_add(*register);
        let registers = self.invariant_registers.iter().fold(1, add);
        let hash = self.jump.java_hash().wrapping_mul(37);
        hash.wrapping_add(registers.wrapping_mul(17)).wrapping_add(self.last_update_count)
    }
}

/// The largest known loops. The result of a search depends on the order of the set.
#[derive(Default)]
pub struct BackwardsReach(JavaHashMap<Jump, ()>);

impl BackwardsReach {
    pub fn add(&mut self, jump: Jump) {
        if jump.to >= jump.from {
            return;
        }
        let to = self.start_of(jump.to);
        let inner = self.0.keys().filter(|known| to <= known.to && jump.from >= known.from);
        for known in inner.copied().collect::<Vec<_>>() {
            self.0.remove(&known);
        }
        self.0.insert(Jump { from: jump.from, to }, ());
    }

    /// `getBackwardsReach`
    pub fn start_of(&self, target: i32) -> i32 {
        self.0.keys().fold(target, |target, known| {
            if known.to < target && target <= known.from { known.to } else { target }
        })
    }
}
