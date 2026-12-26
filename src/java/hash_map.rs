//! `java.util.HashMap` with the JDK's iteration order.
//!
//! Buckets hold insertion order until they are crowded, see `tree.rs`.

use std::cmp::Ordering;

use super::bucket::{Bucket, Entry};
use super::{capacity_for, compare_strings};

const DEFAULT_CAPACITY: usize = 16;
const MAX_LIST_LENGTH: usize = 8;
const MIN_TREEIFY_CAPACITY: usize = 64;

pub trait JavaHash: Eq {
    fn java_hash(&self) -> i32;

    /// `compareTo` for different keys with the same hash, if their class has it.
    fn compare_equal_hashes(&self, _other: &Self) -> Ordering {
        Ordering::Equal
    }
}

/// `String.hashCode()`, computed over UTF-16 units.
pub fn string_hash(s: &str) -> i32 {
    s.encode_utf16().fold(0i32, |h, unit| h.wrapping_mul(31).wrapping_add(unit as i32))
}

/// `Objects.hash`
pub fn hash_all(parts: &[i32]) -> i32 {
    parts.iter().fold(1i32, |hash, part| hash.wrapping_mul(31).wrapping_add(*part))
}

impl<T: JavaHash + ?Sized> JavaHash for std::rc::Rc<T> {
    fn java_hash(&self) -> i32 {
        (**self).java_hash()
    }

    fn compare_equal_hashes(&self, other: &Self) -> Ordering {
        (**self).compare_equal_hashes(other)
    }
}

impl JavaHash for i32 {
    fn java_hash(&self) -> i32 {
        *self
    }
}

impl JavaHash for String {
    fn java_hash(&self) -> i32 {
        string_hash(self)
    }

    fn compare_equal_hashes(&self, other: &Self) -> Ordering {
        compare_strings(self, other)
    }
}

#[derive(Clone)]
pub struct JavaHashMap<K, V> {
    buckets: Vec<Bucket<K, V>>,
    initial_capacity: usize,
    len: usize,
}

impl<K: JavaHash, V> Default for JavaHashMap<K, V> {
    fn default() -> Self {
        Self::with_table_size(DEFAULT_CAPACITY)
    }
}

impl<K: JavaHash, V> Extend<(K, V)> for JavaHashMap<K, V> {
    fn extend<I: IntoIterator<Item = (K, V)>>(&mut self, entries: I) {
        for (key, value) in entries {
            self.insert(key, value);
        }
    }
}

impl<K: JavaHash, V> JavaHashMap<K, V> {
    /// `new HashMap()`
    pub fn new() -> Self {
        Self::default()
    }

    /// `new HashMap(initialCapacity)`
    pub fn with_capacity(capacity: usize) -> Self {
        Self::with_table_size(capacity.max(1).next_power_of_two())
    }

    /// Capacity used by `new HashSet(collection)`.
    pub fn for_set_copy(collection_len: usize) -> Self {
        Self::with_capacity(capacity_for(collection_len).max(DEFAULT_CAPACITY))
    }

    fn with_table_size(initial_capacity: usize) -> Self {
        Self { buckets: Vec::new(), initial_capacity, len: 0 }
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn insert(&mut self, key: K, value: V) -> Option<V> {
        if self.buckets.is_empty() {
            self.buckets.resize_with(self.initial_capacity, Bucket::default);
        }
        let hash = spread(key.java_hash());
        let slot = self.slot(hash);
        let bucket = &mut self.buckets[slot];
        if let Some(entry) = bucket.iter_mut().find(|e| e.hash == hash && e.key == key) {
            return Some(std::mem::replace(&mut entry.value, value));
        }
        let was_tree = bucket.is_tree();
        bucket.add(Entry { hash, key, value }, false);
        if !was_tree && bucket.len() > MAX_LIST_LENGTH {
            self.relieve(slot, 0);
        }
        self.len += 1;
        if self.len > threshold(self.buckets.len()) {
            self.grow();
        }
        None
    }

    /// `computeIfAbsent`, which puts new entries first in their bucket and grows one call later.
    pub fn compute_if_absent(&mut self, key: K, make: impl FnOnce() -> V) -> &mut V {
        if self.buckets.is_empty() {
            self.buckets.resize_with(self.initial_capacity, Bucket::default);
        } else if self.len > threshold(self.buckets.len()) {
            self.grow();
        }
        let (slot, index) = self.find(&key).unwrap_or_else(|| {
            let hash = spread(key.java_hash());
            let slot = self.slot(hash);
            let bucket = &mut self.buckets[slot];
            let was_tree = bucket.is_tree();
            let index = bucket.add(Entry { hash, key, value: make() }, true);
            self.len += 1;
            if was_tree || bucket.len() < MAX_LIST_LENGTH {
                return (slot, index);
            }
            let index = self.relieve(slot, index);
            (self.slot(hash), index)
        });
        &mut self.buckets[slot][index].value
    }

    /// `get`, and `put` if there is nothing.
    pub fn get_or_put_default(&mut self, key: K) -> &mut V
    where
        K: Clone,
        V: Default,
    {
        if !self.contains_key(&key) {
            self.insert(key.clone(), V::default());
        }
        self.get_mut(&key).expect("was just added")
    }

    pub fn get(&self, key: &K) -> Option<&V> {
        let (slot, index) = self.find(key)?;
        Some(&self.buckets[slot][index].value)
    }

    pub fn get_mut(&mut self, key: &K) -> Option<&mut V> {
        let (slot, index) = self.find(key)?;
        Some(&mut self.buckets[slot][index].value)
    }

    pub fn contains_key(&self, key: &K) -> bool {
        self.find(key).is_some()
    }

    pub fn remove(&mut self, key: &K) -> Option<V> {
        let (slot, index) = self.find(key)?;
        self.len -= 1;
        Some(self.buckets[slot].remove(index).value)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&K, &V)> {
        self.buckets.iter().flat_map(|bucket| bucket.iter()).map(|e| (&e.key, &e.value))
    }

    pub fn iter_mut(&mut self) -> impl Iterator<Item = (&K, &mut V)> {
        self.buckets.iter_mut().flat_map(|bucket| bucket.iter_mut()).map(|e| (&e.key, &mut e.value))
    }

    /// Keeps the capacity.
    pub fn clear(&mut self) {
        self.buckets.iter_mut().for_each(Bucket::clear);
        self.len = 0;
    }

    pub fn retain(&mut self, mut is_kept: impl FnMut(&K, &V) -> bool) {
        for bucket in &mut self.buckets {
            bucket.retain(&mut is_kept);
        }
        self.len = self.buckets.iter().map(|bucket| bucket.len()).sum();
    }

    pub fn keys(&self) -> impl Iterator<Item = &K> {
        self.iter().map(|(k, _)| k)
    }

    fn slot(&self, hash: u32) -> usize {
        hash as usize & (self.buckets.len() - 1)
    }

    fn find(&self, key: &K) -> Option<(usize, usize)> {
        if self.buckets.is_empty() {
            return None;
        }
        let hash = spread(key.java_hash());
        let slot = self.slot(hash);
        let index = self.buckets[slot].iter().position(|e| e.hash == hash && e.key == *key)?;
        Some((slot, index))
    }

    /// Does something about a crowded bucket: the JDK enlarges a small table instead of making a
    /// tree. Gives the new index of an entry, which must be the first one of a list.
    fn relieve(&mut self, slot: usize, index: usize) -> usize {
        if self.buckets.len() >= MIN_TREEIFY_CAPACITY {
            return self.buckets[slot].make_tree(index);
        }
        self.grow();
        index
    }

    fn grow(&mut self) {
        let size = self.buckets.len();
        let mut higher = Vec::with_capacity(size);
        for bucket in &mut self.buckets {
            let [low, high] = std::mem::take(bucket).split(size);
            *bucket = low;
            higher.push(high);
        }
        self.buckets.append(&mut higher);
    }
}

/// A key that only equals itself.
#[derive(PartialEq, Eq)]
struct Numbered {
    hash: i32,
    index: usize,
}

impl JavaHash for Numbered {
    fn java_hash(&self) -> i32 {
        self.hash
    }
}

/// The iteration order of a `new HashMap()` with these keys, given by hash and in the order of
/// insertion, whose table once held `peak` of them.
pub fn table_order(hashes: &[i32], peak: usize) -> Vec<usize> {
    let mut map = JavaHashMap::new();
    map.extend(hashes.iter().enumerate().map(|(index, &hash)| (Numbered { hash, index }, ())));
    while !map.is_empty() && peak > threshold(map.buckets.len()) {
        map.grow();
    }
    map.keys().map(|key| key.index).collect()
}

fn spread(hash: i32) -> u32 {
    let hash = hash as u32;
    hash ^ (hash >> 16)
}

fn threshold(capacity: usize) -> usize {
    (capacity as f32 * 0.75) as usize
}
