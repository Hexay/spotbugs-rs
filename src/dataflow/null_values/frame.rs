//! Ports of `IsNullValueFrame` and `IsNullConditionDecision`.

use super::value::NullValue;
use crate::cfg::EdgeKind;
use crate::dataflow::{Frame, ValueFrame, ValueNumber};
use crate::java::JavaHashMap;

type KnownValues = JavaHashMap<ValueNumber, NullValue>;

/// Cloning is for where the original copies a frame, because it changes the capacity of the map.
pub struct NullFrame {
    pub frame: Frame<NullValue>,
    /// What the branch at the end of a block tells.
    pub decision: Option<Decision>,
    /// Values that are not in the frame, but loaded before. `None` if they are not tracked.
    pub known: Option<KnownValues>,
}

/// What is known about the tested value after each side of a branch, `None` where it never goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Decision {
    pub value: Option<ValueNumber>,
    pub jump: Option<NullValue>,
    pub fall_through: Option<NullValue>,
}

impl Decision {
    pub fn on_edge(&self, kind: EdgeKind) -> Option<NullValue> {
        if kind == EdgeKind::IfCmp { self.jump } else { self.fall_through }
    }

    pub fn is_redundant(&self) -> bool {
        self.jump.is_none() || self.fall_through.is_none()
    }

    fn describe(&self) -> String {
        let show = |side: Option<NullValue>| {
            side.map_or_else(|| "INFEASIBLE".to_owned(), |value| value.to_string())
        };
        let value = self.value.map_or_else(|| "NoValue,".to_owned(), |value| value.to_string());
        format!("{value}ifcmp={},fallthru={}", show(self.jump), show(self.fall_through))
    }
}

impl Clone for NullFrame {
    fn clone(&self) -> Self {
        let known = self.known.as_ref().map(|known| {
            // `Util.makeSmallHashMap`
            let mut copy = KnownValues::with_capacity((known.len() as f32 / 0.75 + 2.0) as usize);
            copy.extend(known.iter().map(|(number, value)| (*number, *value)));
            copy
        });
        Self { frame: self.frame.clone(), decision: self.decision, known }
    }
}

impl NullFrame {
    pub fn top(locals: usize, tracks_values: bool) -> Self {
        let known = tracks_values.then(|| KnownValues::with_capacity(3));
        Self { frame: Frame::top(locals), decision: None, known }
    }

    pub fn set_top(&mut self) {
        self.frame.set_top();
        self.known.iter_mut().for_each(KnownValues::clear);
        self.decision = None;
    }

    pub fn known_value(&self, number: ValueNumber) -> Option<NullValue> {
        self.known.as_ref()?.get(&number).copied()
    }

    pub fn set_known(&mut self, number: ValueNumber, value: NullValue) {
        if let Some(known) = &mut self.known {
            known.insert(number, value);
        }
    }

    /// Forgets values that no field is known to have any more.
    pub(super) fn forget_stale(&mut self, numbers: &ValueFrame) {
        if let Some(known) = &mut self.known {
            known.retain(|number, _| numbers.loads.source(*number).is_some());
        }
    }

    pub(super) fn move_to_exception_path(&mut self) {
        for value in self.frame.slots_mut() {
            *value = value.on_exception_path();
        }
        if let Some(known) = &mut self.known {
            let mut replacement = KnownValues::new();
            for (number, value) in known.iter() {
                replacement.insert(*number, value.on_exception_path());
            }
            *known = replacement;
        }
    }

    /// `useNewValueNumberForLoad`
    pub(super) fn renumber(&mut self, old: ValueNumber, new: ValueNumber) {
        let Some(known) = self.known.as_mut().filter(|_| old != new) else { return };
        if let Some(value) = known.get(&old).copied() {
            known.insert(new, value);
            known.remove(&old);
        }
    }

    pub(super) fn change_all(&mut self, change: impl Fn(NullValue) -> NullValue) {
        for value in self.frame.slots_mut() {
            *value = change(*value);
        }
        for (_, value) in self.known.iter_mut().flat_map(KnownValues::iter_mut) {
            *value = change(*value);
        }
    }

    /// `IsNullValueAnalysis.mergeInto`
    pub(super) fn merge(&mut self, other: Self) {
        if other.frame.is_top() {
            return;
        }
        if self.frame.is_top() {
            *self = other.clone();
            return;
        }
        if self.frame.starts_merge(&other.frame) {
            for (mine, theirs) in self.frame.slots_mut().iter_mut().zip(other.frame.slots()) {
                *mine = mine.merge(*theirs);
            }
        }
        let Some((mine, theirs)) = self.known.as_mut().zip(other.known.as_ref()) else { return };
        let mut merged = KnownValues::new();
        for (number, value) in mine.iter() {
            if let Some(other) = theirs.get(number) {
                merged.insert(*number, value.merge(*other));
            }
        }
        mine.clear();
        mine.extend(merged.iter().map(|(number, value)| (*number, *value)));
    }

    pub(super) fn is_same(&self, other: &Self) -> bool {
        self.frame.is_same(&other.frame, |a, b| a == b)
            && self.decision == other.decision
            && match (&self.known, &other.known) {
                (Some(mine), Some(theirs)) => {
                    mine.len() == theirs.len()
                        && mine.iter().all(|(number, value)| theirs.get(number) == Some(value))
                }
                _ => true,
            }
    }

    pub(super) fn describe(&self) -> String {
        let mut text = self.frame.describe("|", |_, value| format!("{value},"));
        if let Some(decision) = &self.decision {
            text += &format!(", [decision={}]", decision.describe());
        }
        if let Some(known) = &self.known {
            let show = |(number, value): (&ValueNumber, &NullValue)| {
                format!("{}->{value}", number.to_string().trim_end_matches(','))
            };
            let known: Vec<_> = known.iter().map(show).collect();
            text += &format!(", [known={{{}}}]", known.join(", "));
        }
        text
    }
}
