//! The versions of the program that have a bug, as far as a report tells them.

use std::cmp::Ordering;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct History {
    pub first: i64,
    /// `NEVER` for a bug that is still there.
    pub last: i64,
    pub is_introduced_by_change: bool,
    pub is_removed_by_change: bool,
}

impl Default for History {
    fn default() -> Self {
        Self {
            first: 0,
            last: Self::NEVER,
            is_introduced_by_change: false,
            is_removed_by_change: false,
        }
    }
}

impl History {
    pub const NEVER: i64 = -1;

    pub fn is_dead(&self) -> bool {
        self.last != Self::NEVER
    }

    /// Whether the original refuses such versions.
    pub fn is_impossible(&self) -> bool {
        self.last >= 0 && self.first > self.last
    }

    /// `MultiversionBugInstanceComparator`, for bugs that are equal otherwise.
    pub fn compare(&self, other: &Self) -> Ordering {
        self.first.cmp(&other.first).then(self.last.cmp(&other.last))
    }
}
