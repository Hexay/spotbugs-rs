//! Which bugs get into the reports: the chain of delegating reporters that `FindBugs2` builds, and
//! the checks of `AbstractBugReporter`.

use std::collections::HashSet;

use super::{Decorators, PriorityAdjuster};
use crate::bugs::BugInstance;
use crate::filter::{ClassScreener, Filter};
use crate::project::SourceFinder;

#[derive(Default)]
pub struct Selection {
    pub categories: Option<HashSet<String>>,
    /// Instance hashes of known bugs.
    pub known_hashes: HashSet<String>,
    pub included: Vec<Filter>,
    pub excluded: Vec<Filter>,
    pub screener: ClassScreener,
    pub decorators: Decorators,
    pub adjuster: PriorityAdjuster,
    pub max_priority: i32,
    pub max_rank: i32,
    /// Skips the adjuster, the limits and the check for application classes.
    pub is_relaxed: bool,
}

impl Selection {
    /// The bug with its final priority, if it is to be reported.
    pub fn select(
        &self,
        mut bug: BugInstance,
        sources: &SourceFinder,
        is_app_class: impl Fn(&str) -> bool,
    ) -> Option<BugInstance> {
        let class = bug.primary_class().map(|class| class.class_name.as_str());
        if class.is_some_and(|name| !self.screener.matches(name))
            || self.decorators.hides(&bug)
            || self.excluded.iter().any(|filter| filter.matches(&bug, sources))
            || !self.included.iter().all(|filter| filter.matches(&bug, sources))
            || self.known_hashes.contains(&bug.instance_hash())
            || self.categories.as_ref().is_some_and(|c| !c.contains(&bug.pattern.category))
        {
            return None;
        }
        if self.is_relaxed {
            return Some(bug);
        }
        if class.is_some_and(|name| !is_app_class(&name.replace('.', "/"))) {
            return None;
        }
        self.adjuster.adjust(&mut bug);
        (bug.priority <= self.max_priority && bug.rank() <= self.max_rank).then_some(bug)
    }
}
