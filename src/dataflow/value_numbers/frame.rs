//! Port of `ValueNumberFrame`.

use std::rc::Rc;

use super::loads::{AvailableLoads, Load};
use super::number::{ValueNumber, ValueNumbers};
use crate::analysis::{FoundField, MemberId};
use crate::dataflow::Frame;
use crate::fast_hash::{FastMap, FastSet};
use crate::stack::FieldSummary;

/// Cloning is for where the original copies a frame, see `AvailableLoads`.
pub struct ValueFrame {
    pub frame: Frame<ValueNumber>,
    pub loads: AvailableLoads,
    /// Loads that gave a value at some time.
    previous_sources: Rc<FastMap<ValueNumber, Load>>,
    /// Some value comes from merging different loads of one field.
    pub has_merged_loads: bool,
    /// Each slot and each load gets at most one number for merged values, however often a block is
    /// visited. These are not copied.
    merged_slots: Option<Vec<Option<ValueNumber>>>,
    merged_loads: FastMap<Load, ValueNumber>,
}

impl Clone for ValueFrame {
    fn clone(&self) -> Self {
        let mut copy = Self::top(self.frame.locals());
        copy.copy_from(self);
        copy
    }
}

impl ValueFrame {
    pub fn top(locals: usize) -> Self {
        Self {
            frame: Frame::top(locals),
            loads: AvailableLoads::default(),
            previous_sources: Rc::default(),
            has_merged_loads: false,
            merged_slots: None,
            merged_loads: FastMap::default(),
        }
    }

    fn copy_from(&mut self, other: &Self) {
        if self.merged_slots.is_none() && other.frame.is_valid() {
            self.merged_slots = Some(vec![None; other.frame.slot_count()]);
        }
        self.loads = other.loads.clone();
        self.previous_sources = other.previous_sources.clone();
        self.frame = other.frame.clone();
    }

    pub fn is_same(&self, other: &Self) -> bool {
        self.frame.is_same(&other.frame, |a, b| a == b)
            && (!self.frame.is_valid() || self.loads.is_same(&other.loads))
    }

    pub(super) fn add_load(&mut self, load: Load, value: Vec<ValueNumber>) {
        let previous = Rc::make_mut(&mut self.previous_sources);
        for number in &value {
            previous.insert(*number, load.clone());
        }
        self.loads.insert(load, value);
    }

    /// `ValueNumberAnalysis.mergeInto`. A frame that is top can still have loads from the last
    /// iteration, and merging them uses up numbers.
    pub(super) fn merge(&mut self, other: &Self, numbers: &mut ValueNumbers) {
        self.merge_loads(other, numbers);
        if self.frame.is_top() {
            self.copy_from(other);
            return;
        }
        if !self.frame.starts_merge(&other.frame) {
            return;
        }
        let merged_slots = self.merged_slots.get_or_insert_with(Vec::new);
        merged_slots.resize(self.frame.slot_count(), None);
        for (slot, merged) in merged_slots.iter_mut().enumerate() {
            let (mine, theirs) = (*self.frame.get(slot), *other.frame.get(slot));
            if mine == theirs {
                continue;
            }
            let merged = *merged.get_or_insert_with(|| {
                let flags = ValueNumber::merged_flags([mine, theirs]) | ValueNumber::PHI_NODE;
                numbers.fresh(flags)
            });
            numbers.merges.add(mine, merged);
            numbers.merges.add(theirs, merged);
            self.frame.set(slot, merged);
        }
    }

    fn merge_loads(&mut self, other: &Self, numbers: &mut ValueNumbers) {
        let mut has_changed = false;
        if other.frame.is_bottom() {
            has_changed = !self.loads.is_empty();
            self.loads = AvailableLoads::default();
        } else if !other.frame.is_top() {
            self.loads.make_modifiable();
            let differs = |(load, value): &(&Load, &Vec<ValueNumber>)| {
                other.loads.get(load) != Some(*value)
            };
            let different: Vec<_> = self
                .loads
                .iter()
                .filter(differs)
                .map(|(load, value)| (load.clone(), value.clone()))
                .collect();
            for (load, mine) in different {
                if let Some(merged) = self.merged_loads.get(&load) {
                    if mine != [*merged] {
                        self.loads.replace(&load, *merged);
                    }
                    continue;
                }
                let theirs = other.loads.get(&load).into_iter().flatten().copied();
                let inputs: Vec<_> = mine.into_iter().chain(theirs).collect();
                let flags = match ValueNumber::merged_flags(inputs.iter().copied()) {
                    -1 => ValueNumber::PHI_NODE,
                    flags => flags | ValueNumber::PHI_NODE,
                };
                let merged = numbers.fresh(flags);
                for input in inputs {
                    numbers.merges.add(input, merged);
                }
                self.loads.replace(&load, merged);
                self.merged_loads.insert(load, merged);
                has_changed = true;
            }
        }
        if self.previous_sources.is_empty() {
            self.previous_sources = other.previous_sources.clone();
        } else if !Rc::ptr_eq(&self.previous_sources, &other.previous_sources) {
            let theirs = other.previous_sources.iter().map(|(value, load)| (*value, load.clone()));
            Rc::make_mut(&mut self.previous_sources).extend(theirs);
        }
        self.has_merged_loads |= has_changed;
    }

    pub(super) fn forget_field(&mut self, field: &FoundField) {
        self.loads.remove_where(|load| load.field.id == field.id);
    }

    pub(super) fn forget_fields(&mut self, fields: &FastSet<Rc<MemberId>>) {
        self.loads.remove_where(|load| fields.contains(&load.field.id));
    }

    /// `killAllLoads`
    pub(super) fn forget_all(&mut self, only_primitive: bool, summary: &FieldSummary) {
        self.loads.remove_where(|Load { field, .. }| {
            (!only_primitive || !field.is_reference())
                && (field.is_volatile() || summary.can_change(field))
        });
    }

    pub(super) fn forget_all_except_of(&mut self, value: Option<ValueNumber>) {
        let kept = value.and_then(|value| self.loads.source(value)).cloned();
        self.loads.remove_where(|load| !load.field.is_final() && Some(load) != kept.as_ref());
    }

    /// Forgets the fields of an object, or the static ones.
    pub(super) fn forget_all_of(&mut self, reference: Option<ValueNumber>, summary: &FieldSummary) {
        self.loads
            .remove_where(|load| load.reference == reference && summary.can_change(&load.field));
    }

    /// The original calls the simple class names packages.
    pub(super) fn forget_with_similar_name(&mut self, class: &str, method: &str) {
        let simple = |name: &str| name.rsplit(['/', '.']).next().unwrap_or_default().to_owned();
        let class = simple(class);
        let method = method.to_lowercase();
        self.loads.remove_where(|Load { field, .. }| {
            field.id.is_static
                && simple(&field.id.class) == class
                && method.contains(&field.id.name.to_lowercase())
        });
    }

    fn any_source(&self, value: ValueNumber) -> Option<&Load> {
        self.loads.source(value).or_else(|| self.previous_sources.get(&value))
    }

    /// `fuzzyMatch`: whether two values are the same, or from loads of the same field.
    pub fn may_be_same(&self, a: ValueNumber, b: ValueNumber) -> bool {
        let is_same_load = || {
            let (a, b) = self.any_source(a).zip(self.any_source(b))?;
            Some(a == b)
        };
        a == b || is_same_load() == Some(true) || a.flags & b.flags != 0
    }

    /// `veryFuzzyMatch`: also if the objects with the fields are gone from the frame.
    pub fn might_be_same(&self, a: ValueNumber, b: ValueNumber) -> bool {
        let is_same_field = || {
            let (a, b) = self.any_source(a).zip(self.any_source(b))?;
            let is_gone = |reference: Option<ValueNumber>| {
                !reference.is_some_and(|value| self.frame.slots().contains(&value))
            };
            Some(a == b || a.field.id == b.field.id && (is_gone(a.reference) || is_gone(b.reference)))
        };
        a == b || is_same_field() == Some(true) || a.flags & b.flags != 0
    }
}
