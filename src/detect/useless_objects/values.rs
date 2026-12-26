//! Which values may be or belong to the new objects of a method, and what happened to those.

use std::collections::{BTreeSet, HashMap};

use crate::cfg::Location;
use crate::dataflow::{Dataflow, ValueNumber, ValueNumbering};
use crate::java::JavaHashMap;
use crate::types::Type;

/// The value numbers of new objects.
pub type Objects = BTreeSet<i32>;

/// A new object.
pub struct ValueInfo {
    pub number: i32,
    pub created: Location,
    pub kind: Type,
    /// The local variable that it is stored in.
    pub variable: Option<String>,
    pub has_object_only_call: bool,
    escaped: bool,
    used: bool,
    derived_escaped: bool,
    /// Its own number and those that it was merged into.
    originals: BTreeSet<i32>,
    /// Values that were read from it.
    derived: BTreeSet<i32>,
}

pub struct Values<'v, 'a> {
    observed: JavaHashMap<i32, ValueInfo>,
    /// Goes below zero, and only zero counts as done.
    count: i64,
    objects: HashMap<i32, Objects>,
    numbers: &'v Dataflow<ValueNumbering<'a>>,
}

impl ValueInfo {
    pub fn new(number: i32, created: Location, kind: Type) -> Self {
        Self {
            number,
            created,
            kind,
            variable: None,
            has_object_only_call: false,
            escaped: false,
            used: false,
            derived_escaped: false,
            originals: BTreeSet::new(),
            derived: BTreeSet::new(),
        }
    }

    fn is_useless(&self) -> bool {
        let is_stored = self.variable.is_some();
        let is_changed = self.has_object_only_call && (!self.used || is_stored);
        !self.escaped && (is_changed || self.used && is_stored)
    }
}

/// Sets a flag and tells whether it was not set before.
fn set(flag: &mut bool) -> bool {
    !std::mem::replace(flag, true)
}

impl<'v, 'a> Values<'v, 'a> {
    pub fn new(
        mut observed: JavaHashMap<i32, ValueInfo>,
        numbers: &'v Dataflow<ValueNumbering<'a>>,
    ) -> Self {
        let mut objects: HashMap<i32, Objects> = HashMap::new();
        for (number, info) in observed.iter_mut() {
            info.originals = merged_into(numbers, *number);
            info.originals.insert(*number);
            for original in &info.originals {
                objects.entry(*original).or_default().insert(*number);
            }
        }
        Self { count: observed.len() as i64, observed, objects, numbers }
    }

    pub fn is_done(&self) -> bool {
        self.count == 0
    }

    pub fn is_observed(&self, value: ValueNumber) -> bool {
        self.observed.contains_key(&value.number)
    }

    pub fn useless(&self) -> impl Iterator<Item = &ValueInfo> {
        self.observed.iter().map(|(_, info)| info).filter(|info| info.is_useless())
    }

    /// `getLiveVals`: nothing if all objects that the value belongs to have escaped.
    pub fn live(&self, value: ValueNumber) -> Option<Objects> {
        let all = self.objects.get(&value.number)?.iter().copied();
        let is_live = |object: &i32| self.observed.get(object).is_some_and(|info| !info.escaped);
        Some(all.filter(is_live).collect()).filter(|live: &Objects| !live.is_empty())
    }

    /// `escaped`
    pub fn has_escaped(&self, value: ValueNumber) -> bool {
        let Some(objects) = self.objects.get(&value.number) else { return true };
        objects.iter().any(|object| self.observed.get(object).is_some_and(|info| info.escaped))
    }

    /// Whether any of the changes made something new known.
    pub fn change(
        &mut self,
        objects: &Objects,
        mut change: impl FnMut(&mut ValueInfo) -> bool,
    ) -> bool {
        objects.iter().fold(false, |has_changed, object| {
            self.observed.get_mut(object).is_some_and(&mut change) || has_changed
        })
    }

    pub fn escape(&mut self, objects: &Objects) -> bool {
        self.count -= objects.len() as i64;
        self.change(objects, |info| set(&mut info.escaped))
    }

    pub fn escape_derived(&mut self, objects: &Objects, value: ValueNumber) -> bool {
        self.change(objects, |info| {
            info.originals.contains(&value.number) && set(&mut info.derived_escaped)
        })
    }

    pub fn change_object_only(&mut self, objects: &Objects, value: ValueNumber) -> bool {
        let mut escaped = 0;
        let has_changed = self.change(objects, |info| {
            let is_derived = !info.derived_escaped && info.derived.contains(&value.number);
            if info.originals.contains(&value.number) || is_derived {
                return set(&mut info.has_object_only_call);
            }
            escaped += 1;
            set(&mut info.escaped)
        });
        self.count -= escaped;
        has_changed
    }

    /// Initialized arrays that are passed to a method are not reported.
    pub fn escape_initialized_arrays(&mut self, objects: &Objects, value: ValueNumber) {
        let mut escaped = 0;
        self.change(objects, |info| {
            let is_array = matches!(info.kind, Type::Array(..));
            if is_array
                && info.has_object_only_call
                && info.variable.is_none()
                && info.number == value.number
            {
                info.escaped = true;
                escaped += 1;
            }
            false
        });
        self.count -= escaped;
    }

    /// `propagateValues`: `value` was computed from the objects, maybe by reading from `source`.
    pub fn propagate(
        &mut self,
        objects: &Objects,
        source: Option<ValueNumber>,
        value: ValueNumber,
    ) -> bool {
        let number = value.number;
        if objects.len() == 1 && objects.contains(&number) {
            return false;
        }
        let mut has_changed = self.change(objects, |info| set(&mut info.used));
        if let Some(source) = source {
            has_changed |= self.change(objects, |info| {
                info.originals.contains(&source.number) && info.derived.insert(number)
            });
        }
        for number in merged_into(self.numbers, number).into_iter().chain([number]) {
            let known = self.objects.entry(number).or_default();
            for object in objects {
                has_changed |= known.insert(*object);
            }
        }
        has_changed
    }
}

fn merged_into(numbers: &Dataflow<ValueNumbering>, number: i32) -> BTreeSet<i32> {
    numbers.analysis.with_numbers(|numbers| numbers.merges.transitive_outputs(number))
}
