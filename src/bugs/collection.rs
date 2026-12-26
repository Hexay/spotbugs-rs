//! Port of the ordering and occurrence numbers in `SortedBugCollection`.

use std::collections::HashMap;

use super::BugInstance;

#[derive(Default, Clone)]
pub struct BugCollection(Vec<BugInstance>);

pub struct Occurrence {
    pub number: usize,
    pub max: usize,
}

impl BugCollection {
    /// Drops duplicates of an earlier bug and returns false for them.
    pub fn add(&mut self, bug: BugInstance) -> bool {
        let found = self.0.binary_search_by(|other| {
            other.compare(&bug).then_with(|| other.history.compare(&bug.history))
        });
        if let Err(position) = found {
            self.0.insert(position, bug);
        }
        found.is_err()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn iter(&self) -> std::slice::Iter<'_, BugInstance> {
        self.0.iter()
    }

    /// The order stays as it is, like in the `TreeSet` of the original.
    pub fn iter_mut(&mut self) -> std::slice::IterMut<'_, BugInstance> {
        self.0.iter_mut()
    }

    pub fn retain(&mut self, is_kept: impl FnMut(&BugInstance) -> bool) {
        self.0.retain(is_kept);
    }

    /// Numbers bugs that share an instance hash, in report order.
    pub fn occurrences(&self) -> Vec<Occurrence> {
        let hashes: Vec<String> = self.0.iter().map(BugInstance::instance_hash).collect();
        let mut seen: HashMap<&str, usize> = HashMap::new();
        let mut numbers = Vec::with_capacity(hashes.len());
        for hash in &hashes {
            let count = seen.entry(hash).or_default();
            numbers.push(*count);
            *count += 1;
        }
        let pairs = numbers.into_iter().zip(&hashes);
        pairs.map(|(number, hash)| Occurrence { number, max: seen[hash.as_str()] - 1 }).collect()
    }
}

impl IntoIterator for BugCollection {
    type Item = BugInstance;
    type IntoIter = std::vec::IntoIter<BugInstance>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}
