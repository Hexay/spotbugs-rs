//! Ports of `AvailableLoad` and `AvailableLoadBiMap`: fields whose values are known.

use std::cell::Cell;
use std::rc::Rc;

use super::ValueNumber;
use crate::analysis::FoundField;
use crate::fast_hash::FastMap;
use crate::java::{capacity_for, JavaHash, JavaHashMap};

/// A field of an object, or a static field.
#[derive(Debug, Clone)]
pub struct Load {
    pub reference: Option<ValueNumber>,
    pub field: Rc<FoundField>,
}

/// Merging gives numbers to the loads in the iteration order of the original, which depends on the
/// capacity of the map. That is why it matters when the map is copied, and so this type has a flag
/// for being modifiable and must be cloned exactly where the original copies a frame.
#[derive(Default)]
pub struct AvailableLoads {
    is_modifiable: Cell<bool>,
    values: Rc<JavaHashMap<Load, Vec<ValueNumber>>>,
    /// The last load that is known to give a value.
    sources: Rc<FastMap<ValueNumber, Load>>,
}

impl PartialEq for Load {
    fn eq(&self, other: &Self) -> bool {
        self.reference == other.reference && self.field.id == other.field.id
    }
}

impl Eq for Load {}

impl std::hash::Hash for Load {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.reference.hash(state);
        self.field.id.name.hash(state);
    }
}

impl JavaHash for Load {
    fn java_hash(&self) -> i32 {
        self.reference.map_or(0, |value| value.java_hash()) ^ self.field.id.java_hash()
    }
}

impl Clone for AvailableLoads {
    fn clone(&self) -> Self {
        self.is_modifiable.set(false);
        Self {
            is_modifiable: Cell::new(false),
            values: self.values.clone(),
            sources: self.sources.clone(),
        }
    }
}

impl AvailableLoads {
    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = (&Load, &Vec<ValueNumber>)> {
        self.values.iter()
    }

    pub fn get(&self, load: &Load) -> Option<&Vec<ValueNumber>> {
        self.values.get(load)
    }

    pub fn static_field(&self, field: &FoundField) -> Option<&Vec<ValueNumber>> {
        self.get(&Load { reference: None, field: Rc::new(field.clone()) })
    }

    pub fn source(&self, value: ValueNumber) -> Option<&Load> {
        self.sources.get(&value)
    }

    pub fn is_same(&self, other: &Self) -> bool {
        self.values.len() == other.values.len()
            && self.iter().all(|(load, values)| other.get(load) == Some(values))
    }

    /// `ValueNumberFrame.getUpdateableAvailableLoadMap`
    pub(super) fn make_modifiable(&mut self) {
        if self.is_modifiable.replace(true) {
            return;
        }
        let size = self.values.len();
        let needed = if size == 0 { 0 } else { capacity_for(size) };
        let mut values = JavaHashMap::with_capacity(needed.max(size + 4));
        for (load, value) in self.iter() {
            values.insert(load.clone(), value.clone());
        }
        let pairs =
            values.iter().flat_map(|(load, values)| values.iter().map(|v| (*v, load.clone())));
        self.sources = Rc::new(pairs.collect());
        self.values = Rc::new(values);
    }

    fn parts(
        &mut self,
    ) -> (&mut JavaHashMap<Load, Vec<ValueNumber>>, &mut FastMap<ValueNumber, Load>) {
        self.make_modifiable();
        let values = Rc::get_mut(&mut self.values).expect("clones are not modifiable");
        (values, Rc::make_mut(&mut self.sources))
    }

    pub(super) fn insert(&mut self, load: Load, value: Vec<ValueNumber>) {
        let (values, sources) = self.parts();
        for number in &value {
            sources.insert(*number, load.clone());
        }
        values.insert(load, value);
    }

    /// Unlike `insert`, this forgets where the old values came from.
    pub(super) fn replace(&mut self, load: &Load, value: ValueNumber) {
        let (values, sources) = self.parts();
        for old in values.insert(load.clone(), vec![value]).into_iter().flatten() {
            sources.remove(&old);
        }
        sources.insert(value, load.clone());
    }

    pub(super) fn remove_where(&mut self, mut is_lost: impl FnMut(&Load) -> bool) {
        let lost: Vec<Load> = self.values.keys().filter(|load| is_lost(load)).cloned().collect();
        if lost.is_empty() {
            return;
        }
        let (values, sources) = self.parts();
        for old in lost.iter().filter_map(|load| values.remove(load)).flatten() {
            sources.remove(&old);
        }
    }
}
