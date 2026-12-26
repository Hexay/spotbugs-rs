//! Copies and views of arrays and buffers that come from a field or a parameter.

use std::collections::HashMap;
use std::rc::Rc;

use crate::analysis::MemberId;
use crate::stack::{Item, ItemRef};

/// How a value was made from another one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Derivation {
    Clone,
    Duplicate,
    Array,
    Wrap,
}

impl Derivation {
    pub const ALL: [Self; 4] = [Self::Clone, Self::Duplicate, Self::Array, Self::Wrap];
}

/// What the other value was.
pub enum Origin {
    Field(Rc<MemberId>),
    Parameter(ItemRef),
}

/// Never cleared, not even between classes, as in the original.
#[derive(Default)]
pub struct Derived {
    fields: [ItemMap<Rc<MemberId>>; 4],
    parameters: [ItemMap<ItemRef>; 4],
}

impl Derived {
    pub fn add(&mut self, value: ItemRef, derivation: Derivation, origin: Origin) {
        match origin {
            Origin::Field(field) => self.fields[derivation as usize].insert(value, field),
            Origin::Parameter(item) => self.parameters[derivation as usize].insert(value, item),
        }
    }

    pub fn field(&self, value: &ItemRef, derivation: Derivation) -> Option<&Rc<MemberId>> {
        self.fields[derivation as usize].get(value)
    }

    pub fn parameter(&self, value: &ItemRef, derivation: Derivation) -> Option<&ItemRef> {
        self.parameters[derivation as usize].get(value)
    }
}

/// A `HashMap` whose keys can change while they are in it, after which few lookups find them.
struct ItemMap<V>(HashMap<(Rc<str>, i32), Vec<Entry<V>>>);

struct Entry<V> {
    key: ItemRef,
    /// The key as it was when its hash was computed.
    hashed: Item,
    value: V,
}

impl<V> Default for ItemMap<V> {
    fn default() -> Self {
        Self(HashMap::new())
    }
}

impl<V> ItemMap<V> {
    fn insert(&mut self, key: ItemRef, value: V) {
        let hashed = key.borrow().clone();
        let entries = self.0.entry(bucket(&hashed)).or_default();
        match entries.iter_mut().find(|entry| entry.has_key(&key)) {
            Some(entry) => entry.value = value,
            None => entries.push(Entry { key, hashed, value }),
        }
    }

    fn get(&self, key: &ItemRef) -> Option<&V> {
        let entries = self.0.get(&bucket(&key.borrow()))?;
        entries.iter().find(|entry| entry.has_key(key)).map(|entry| &entry.value)
    }
}

impl<V> Entry<V> {
    fn has_key(&self, key: &ItemRef) -> bool {
        self.hashed.has_hash_of(&key.borrow()) && (Rc::ptr_eq(&self.key, key) || self.key == *key)
    }
}

fn bucket(item: &Item) -> (Rc<str>, i32) {
    (item.signature.clone(), item.register)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loses_keys_that_change() {
        let mut map = ItemMap::default();
        let key = Item::new("[I").into_ref();
        map.insert(key.clone(), 1);
        assert_eq!(map.get(&Item::new("[I").into_ref()), Some(&1));
        key.borrow_mut().is_null = true;
        assert_eq!(map.get(&key), None);
        assert_eq!(map.get(&Item::new("[I").into_ref()), None);
        key.borrow_mut().is_null = false;
        key.borrow_mut().field_loaded_from_register = 2;
        assert_eq!(map.get(&key), Some(&1));
    }
}
