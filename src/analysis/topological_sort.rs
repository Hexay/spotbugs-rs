//! Port of `TopologicalSort.sortByCallGraph`: what is called comes before its callers.

use std::collections::HashSet;

use crate::java::{JavaHash, JavaHashMap};

/// The items that still have to be placed, by index, with the calls between them.
struct Graph {
    calls: Vec<HashSet<usize>>,
    callers: Vec<HashSet<usize>>,
}

impl Graph {
    /// Leaves out calls in both directions.
    fn new(calls: Vec<HashSet<usize>>) -> Self {
        let one_way = |from: usize| {
            let targets = calls[from].iter().copied();
            targets.filter(|to| !calls[*to].contains(&from)).collect::<HashSet<_>>()
        };
        let calls: Vec<_> = (0..calls.len()).map(one_way).collect();
        let mut callers = vec![HashSet::new(); calls.len()];
        for (from, targets) in calls.iter().enumerate() {
            for to in targets {
                callers[*to].insert(from);
            }
        }
        Self { calls, callers }
    }

    fn remove(&mut self, item: usize) {
        for called in std::mem::take(&mut self.calls[item]) {
            self.callers[called].remove(&item);
        }
        for caller in std::mem::take(&mut self.callers[item]) {
            self.calls[caller].remove(&item);
        }
    }

    /// Higher for an item that others wait for.
    fn score(&self, item: usize) -> i32 {
        let weight = |others: &HashSet<usize>| if others.len() == 1 { 2 } else { 1 };
        let needed_by: i32 = self.callers[item].iter().map(|c| weight(&self.calls[*c])).sum();
        let needs: i32 = self.calls[item].iter().map(|c| weight(&self.callers[*c])).sum();
        needed_by - needs
    }
}

/// Returns indexes. `calls` has the indexes of the items that each item calls, and `bonus` decides
/// between items that call each other.
pub fn topological_sort<K: JavaHash + Clone>(
    items: &[K],
    calls: Vec<HashSet<usize>>,
    bonus: impl Fn(usize) -> i32,
) -> Vec<usize> {
    let mut graph = Graph::new(calls);
    // Ties depend on the iteration order of the original's set.
    let mut remaining = JavaHashMap::for_set_copy(items.len());
    for (index, item) in items.iter().enumerate() {
        remaining.insert(item.clone(), index);
    }
    let (mut first, mut last) = (Vec::new(), Vec::new());
    while !remaining.is_empty() {
        let mut found = false;
        let mut best: Option<(i32, usize)> = None;
        let candidates: Vec<usize> = remaining.iter().map(|(_, index)| *index).collect();
        for item in candidates {
            if graph.calls[item].is_empty() {
                first.push(item);
            } else if graph.callers[item].is_empty() {
                last.push(item);
            } else {
                let score = 5 * graph.score(item) + bonus(item);
                if best.is_none_or(|(best, _)| best < score) {
                    best = Some((score, item));
                }
                continue;
            }
            graph.remove(item);
            remaining.remove(&items[item]);
            found = true;
        }
        if let (false, Some((_, item))) = (found, best) {
            first.push(item);
            graph.remove(item);
            remaining.remove(&items[item]);
        }
    }
    first.into_iter().chain(last.into_iter().rev()).collect()
}
