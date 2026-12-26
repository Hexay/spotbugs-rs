//! Port of `BugRanker` for the core plugin.

use std::collections::HashMap;

const VISIBLE_RANK_MIN: i32 = 1;
pub const VISIBLE_RANK_MAX: i32 = 20;

#[derive(Default)]
struct Scorer {
    /// Adjustment, and whether it is added to the next, more general level.
    adjustments: HashMap<String, (i32, bool)>,
}

impl Scorer {
    fn get(&self, key: &str) -> (i32, bool) {
        self.adjustments.get(key).copied().unwrap_or((0, true))
    }
}

pub struct Ranker {
    patterns: Scorer,
    kinds: Scorer,
    categories: Scorer,
}

impl Ranker {
    pub fn new(table: &str) -> Self {
        let mut ranker = Self {
            patterns: Scorer::default(),
            kinds: Scorer::default(),
            categories: Scorer::default(),
        };
        for line in table.lines() {
            let parts: Vec<&str> = line.split_whitespace().collect();
            let [value, level, keys] = parts[..] else { continue };
            let scorer = match level {
                "BugPattern" => &mut ranker.patterns,
                "BugKind" => &mut ranker.kinds,
                _ => &mut ranker.categories,
            };
            let relative = value.starts_with(['+', '-']);
            let amount = value.parse().expect("bundled rank is a number");
            for key in keys.split(',') {
                scorer.adjustments.insert(key.to_owned(), (amount, relative));
            }
        }
        ranker
    }

    pub fn rank(&self, pattern: &str, kind: &str, category: &str) -> i32 {
        let mut rank = 0;
        let levels = [(&self.patterns, pattern), (&self.kinds, kind), (&self.categories, category)];
        for (scorer, key) in levels {
            let (amount, relative) = scorer.get(key);
            rank += amount;
            if !relative {
                break;
            }
        }
        rank
    }
}

pub fn adjust_rank(base: i32, priority: i32) -> i32 {
    let adjusted = base
        + match priority {
            1 => 0,
            2 => 2,
            3 => 5,
            _ => 10,
        };
    if base > VISIBLE_RANK_MAX {
        adjusted
    } else {
        adjusted.clamp(VISIBLE_RANK_MIN, VISIBLE_RANK_MAX)
    }
}
