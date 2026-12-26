//! Ports of `ObligationSet`, `State` and `StateSet`: what may be open, and on which path.

use crate::analysis::{Action, Obligation};
use crate::cfg::BlockId;
use crate::dataflow::{AnalysisError, Result};
use crate::java::{JavaHash, JavaHashMap};

/// How often each obligation has to be met.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Counts(Vec<u16>);

#[derive(Debug, Clone)]
pub struct OpenState {
    pub open: Counts,
    /// Blocks since the first obligation.
    pub path: Vec<BlockId>,
}

#[derive(Debug, Clone, Default)]
pub struct OpenStates {
    pub is_top: bool,
    pub is_exceptional: bool,
    /// Without two that have the same obligations, and in the order of the original's `HashMap`.
    pub all: Vec<OpenState>,
}

impl JavaHash for Counts {
    fn java_hash(&self) -> i32 {
        let hashes = self.0.iter().enumerate().map(|(id, count)| {
            (id as i32).wrapping_mul(13).wrapping_mul(i32::from(*count))
        });
        hashes.fold(0, i32::wrapping_add)
    }
}

impl Counts {
    pub fn new(kinds: usize) -> Self {
        Self(vec![0; kinds])
    }

    pub fn of(&self, obligation: Obligation) -> u16 {
        self.0[obligation]
    }

    pub fn add(&mut self, obligation: Obligation) {
        self.0[obligation] += 1;
    }

    fn remove(&mut self, obligation: Obligation) {
        self.0[obligation] = self.0[obligation].saturating_sub(1);
    }

    pub fn is_empty(&self) -> bool {
        self.0.iter().all(|count| *count == 0)
    }

    pub fn describe(&self, name: impl Fn(Obligation) -> String) -> String {
        let open = self.0.iter().enumerate().filter(|(_, count)| **count > 0);
        let open: Vec<_> = open.map(|(id, count)| format!("{} x {count}", name(id))).collect();
        format!("{{{}}}", open.join(","))
    }
}

/// Of several states with the same obligations the last one counts.
fn hashed(states: impl Iterator<Item = OpenState>) -> Vec<OpenState> {
    let mut map = JavaHashMap::new();
    for state in states {
        map.insert(state.open.clone(), state);
    }
    map.iter().map(|(_, state)| state.clone()).collect()
}

impl OpenStates {
    pub fn set_top(&mut self) {
        *self = Self { is_top: true, ..Self::default() };
    }

    /// Paths make no difference.
    pub fn is_same(&self, other: &Self) -> bool {
        self.is_top == other.is_top
            && self.is_exceptional == other.is_exceptional
            && self.all.len() == other.all.len()
            && self.all.iter().all(|a| other.all.iter().any(|b| a.open == b.open))
    }

    /// `kinds` is the number of obligations that there are.
    pub fn apply(&mut self, action: Action, block: BlockId, kinds: usize) -> Result<()> {
        let is_known = self.all.iter().any(|state| state.path.contains(&block));
        if is_known && action != Action::Clear {
            return Err(AnalysisError::InLoop);
        }
        match action {
            Action::Clear => *self = Self::default(),
            Action::Add(obligation) => {
                if self.all.is_empty() {
                    self.all.push(OpenState { open: Counts::new(kinds), path: Vec::new() });
                }
                self.all.iter_mut().for_each(|state| state.open.add(obligation));
                self.all = hashed(self.all.drain(..));
            }
            Action::Delete(obligation) => {
                self.all.iter_mut().for_each(|state| state.open.remove(obligation));
                self.all = hashed(self.all.drain(..).filter(|state| !state.open.is_empty()));
            }
        }
        Ok(())
    }

    /// Keeps the shorter path to the same obligations.
    pub fn merge(&mut self, other: Self) {
        let mut merged = JavaHashMap::new();
        for state in other.all {
            merged.insert(state.open.clone(), state);
        }
        for state in self.all.drain(..) {
            let is_shorter = |known: &OpenState| known.path.len() < state.path.len();
            if !merged.get(&state.open).is_some_and(is_shorter) {
                merged.insert(state.open.clone(), state);
            }
        }
        self.all = merged.iter().map(|(_, state)| state.clone()).collect();
    }
}
