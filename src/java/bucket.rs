//! A bucket of `java.util.HashMap`: a list, or a tree if it once was crowded.

use super::tree::Tree;
use super::JavaHash;

const MAX_TREE_SIZE_FOR_LIST: usize = 6;

#[derive(Clone)]
pub struct Entry<K, V> {
    /// After `HashMap.hash`.
    pub hash: u32,
    pub key: K,
    pub value: V,
}

/// Dereferences to the entries in the order of iteration.
#[derive(Clone)]
pub struct Bucket<K, V> {
    entries: Vec<Entry<K, V>>,
    tree: Option<Box<Tree>>,
}

impl<K, V> Default for Bucket<K, V> {
    fn default() -> Self {
        Self::list(Vec::new())
    }
}

impl<K, V> std::ops::Deref for Bucket<K, V> {
    type Target = [Entry<K, V>];

    fn deref(&self) -> &Self::Target {
        &self.entries
    }
}

impl<K, V> std::ops::DerefMut for Bucket<K, V> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.entries
    }
}

impl<K, V> Bucket<K, V> {
    fn list(entries: Vec<Entry<K, V>>) -> Self {
        Self { entries, tree: None }
    }

    pub fn is_tree(&self) -> bool {
        self.tree.is_some()
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// `HashMap.remove`
    pub fn remove(&mut self, index: usize) -> Entry<K, V> {
        let is_small = self.tree.as_ref().is_some_and(|tree| tree.is_small());
        if is_small || self.entries.len() == 1 {
            self.tree = None;
        }
        let removed = self.remove_in_scan(index);
        self.root_to_front(0);
        removed
    }

    /// `Iterator.remove`, which leaves the other entries in place.
    fn remove_in_scan(&mut self, index: usize) -> Entry<K, V> {
        if let Some(tree) = &mut self.tree {
            tree.remove(index);
        }
        self.entries.remove(index)
    }

    pub fn retain(&mut self, mut is_kept: impl FnMut(&K, &V) -> bool) {
        if self.tree.is_none() {
            return self.entries.retain(|e| is_kept(&e.key, &e.value));
        }
        let mut index = 0;
        while let Some(entry) = self.entries.get(index) {
            if is_kept(&entry.key, &entry.value) {
                index += 1;
            } else if self.entries.len() == 1 {
                self.clear();
            } else {
                self.remove_in_scan(index);
            }
        }
    }

    /// Follows the entry at an index, and gives its new one.
    fn root_to_front(&mut self, index: usize) -> usize {
        let Some(tree) = &mut self.tree else { return index };
        let root = tree.move_root_to_front();
        self.entries[..=root].rotate_right(1);
        match index.cmp(&root) {
            std::cmp::Ordering::Less => index + 1,
            std::cmp::Ordering::Equal => 0,
            std::cmp::Ordering::Greater => index,
        }
    }
}

impl<K: JavaHash, V> Bucket<K, V> {
    /// Adds a new entry at an end if this is a list. Gives its index.
    pub fn add(&mut self, entry: Entry<K, V>, is_first: bool) -> usize {
        let entries = &self.entries;
        let index = match &mut self.tree {
            Some(tree) => tree.insert(entry.hash as i32, |other| {
                entry.key.compare_equal_hashes(&entries[other].key)
            }),
            None if is_first => 0,
            None => entries.len(),
        };
        self.entries.insert(index, entry);
        self.root_to_front(index)
    }

    /// `treeifyBin`. Gives the new index of an entry.
    pub fn make_tree(&mut self, index: usize) -> usize {
        let hashes: Vec<i32> = self.entries.iter().map(|e| e.hash as i32).collect();
        let key = |index: usize| &self.entries[index].key;
        let tree = Tree::new(&hashes, |a, b| key(a).compare_equal_hashes(key(b)));
        self.tree = Some(Box::new(tree));
        self.root_to_front(index)
    }

    /// Distributes the entries when the table grows from `size` to twice of it.
    pub fn split(self, size: usize) -> [Self; 2] {
        let is_low = |entry: &Entry<K, V>| entry.hash as usize & size == 0;
        if self.entries.iter().all(is_low) {
            return [self.shrunk(), Self::default()];
        }
        if !self.entries.iter().any(is_low) {
            return [Self::default(), self.shrunk()];
        }
        let was_tree = self.is_tree();
        let (low, high) = self.entries.into_iter().partition(is_low);
        [low, high].map(|entries: Vec<_>| {
            let mut bucket = Self::list(entries);
            if was_tree && bucket.len() > MAX_TREE_SIZE_FOR_LIST {
                bucket.make_tree(0);
            }
            bucket
        })
    }

    fn shrunk(mut self) -> Self {
        if self.entries.len() <= MAX_TREE_SIZE_FOR_LIST {
            self.tree = None;
        }
        self
    }
}
