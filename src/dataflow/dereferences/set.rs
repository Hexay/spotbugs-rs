//! Port of `UnconditionalValueDerefSet`.

use std::collections::{BTreeMap, BTreeSet};

use crate::cfg::{Cfg, Location};
use crate::dataflow::{ValueFrame, ValueNumber};

/// The order of the original depends on addresses, so a fixed one is as good.
pub type Locations = BTreeSet<Location>;

/// Values that will certainly be dereferenced, with the places.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DerefSet {
    pub is_top: bool,
    numbers: BTreeSet<i32>,
    locations: BTreeMap<ValueNumber, Locations>,
}

impl DerefSet {
    pub fn top() -> Self {
        Self { is_top: true, ..Self::default() }
    }

    pub fn is_empty(&self) -> bool {
        !self.is_top && self.numbers.is_empty()
    }

    pub fn contains(&self, value: ValueNumber) -> bool {
        self.numbers.contains(&value.number)
    }

    /// `getUnconditionalDerefLocationSet`
    pub fn locations(&self, value: ValueNumber) -> Locations {
        self.locations.get(&value).cloned().unwrap_or_default()
    }

    /// `getValueNumbersThatAreUnconditionallyDereferenced`
    pub fn values(&self) -> impl Iterator<Item = ValueNumber> + '_ {
        self.locations.iter().filter(|(_, at)| !at.is_empty()).map(|(value, _)| *value)
    }

    pub(super) fn add(&mut self, value: ValueNumber, at: Location) {
        self.numbers.insert(value.number);
        self.locations.entry(value).or_default().insert(at);
    }

    pub(super) fn set(&mut self, value: ValueNumber, locations: Locations) {
        self.numbers.insert(value.number);
        self.locations.insert(value, locations);
    }

    pub(super) fn remove(&mut self, value: ValueNumber) {
        self.numbers.remove(&value.number);
        self.locations.remove(&value);
    }

    /// Keeps what both have, and of `skipped` what this one has.
    pub(super) fn merge(&mut self, other: &Self, skipped: Option<ValueNumber>) {
        let is_skipped = |number: i32| skipped.is_some_and(|skipped| skipped.number == number);
        self.numbers.retain(|number| is_skipped(*number) || other.numbers.contains(number));
        let numbers = &self.numbers;
        self.locations
            .retain(|value, _| Some(*value) == skipped || numbers.contains(&value.number));
        for (value, locations) in &other.locations {
            let is_kept = Some(*value) != skipped && numbers.contains(&value.number);
            if is_kept && !locations.is_empty() {
                self.locations.entry(*value).or_default().extend(locations);
            }
        }
    }

    /// `cleanDerefSet`: forgets values that are not in a frame.
    pub(super) fn retain_known(&mut self, frame: &ValueFrame) {
        let loaded = frame.loads.iter().flat_map(|(_, values)| values);
        let known: BTreeSet<_> = frame.frame.slots().iter().chain(loaded).collect();
        let gone: Vec<_> =
            self.locations.keys().filter(|value| !known.contains(value)).copied().collect();
        gone.into_iter().for_each(|value| self.remove(value));
    }

    pub(super) fn describe(&self, cfg: &Cfg) -> String {
        if self.is_top {
            return "[TOP]".to_owned();
        }
        let show = |number: &i32| {
            let found = self.locations.iter().find(|(value, _)| value.number == *number);
            let mut places: Vec<_> = found.into_iter().flat_map(|(_, places)| places).collect();
            places.dedup_by_key(|at| at.handle);
            let places = places
                .into_iter()
                .map(|at| format!("({}:{})", at.block, cfg.code.position(at.handle)));
            format!("{{{number}:{}}}", places.collect::<Vec<_>>().join(","))
        };
        format!("[{}]", self.numbers.iter().map(show).collect::<Vec<_>>().join(","))
    }
}
