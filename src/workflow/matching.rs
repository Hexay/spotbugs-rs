//! Port of the search in `Update` for bugs that two versions have in common.

use std::cmp::Ordering;
use std::collections::{HashMap, VecDeque};

use super::insensitive::Insensitive;
use super::sloppy::Renames;
use crate::bugs::{BugAnnotation, BugInstance};
use crate::java::{JavaHashMap, TreeMap};

#[derive(Default)]
pub struct Rules {
    pub keeps_packages: bool,
    pub is_precise: bool,
    pub is_sloppy: bool,
    pub compares_priority: bool,
    pub resurrects_nothing: bool,
}

pub struct Matches {
    /// By the index of a new bug.
    pub old_of_new: Vec<Option<usize>>,
    pub is_old_matched: Vec<bool>,
}

struct Search<'a> {
    old: &'a [&'a BugInstance],
    new: &'a [&'a BugInstance],
    matches: Matches,
    /// Of the new bugs.
    sequence: i64,
    resurrects_nothing: bool,
}

type Compare<'a> = &'a dyn Fn(&BugInstance, &BugInstance) -> Ordering;

pub fn match_bugs(
    old: &[&BugInstance],
    new: &[&BugInstance],
    sequence: i64,
    rules: &Rules,
) -> Matches {
    let matches =
        Matches { old_of_new: vec![None; new.len()], is_old_matched: vec![false; old.len()] };
    let resurrects_nothing = rules.resurrects_nothing;
    let mut search = Search { old, new, matches, sequence, resurrects_nothing };
    let is_live = |bug: &BugInstance| !bug.history.is_dead();
    let mut comparator =
        Insensitive { compares_priority: rules.compares_priority, ..Insensitive::default() };

    search.run(&|a, b| comparator.compare(a, b), &is_live);
    search.run(&|a, b| comparator.compare(a, b), &|bug| {
        is_live(bug) || bug.history.is_removed_by_change
    });
    search.run(&|a, b| comparator.compare(a, b), &|_| true);
    if !rules.is_precise {
        comparator.ignores_kind = true;
        search.run(&|a, b| comparator.compare(a, b), &is_live);
    }
    if !rules.keeps_packages {
        comparator.renames = search.moved_classes();
        if !comparator.renames.0.is_empty() {
            comparator.ignores_kind = false;
            search.run(&|a, b| comparator.compare(a, b), &is_live);
            if !rules.is_precise {
                comparator.ignores_kind = true;
                search.run(&|a, b| comparator.compare(a, b), &is_live);
            }
        }
    }
    if rules.is_sloppy {
        search.run(&|a, b| Renames::default().compare_sloppily(a, b), &is_live);
    }
    search.matches
}

impl Search<'_> {
    /// `matchBugs` with a comparator
    fn run(&mut self, compare: Compare, is_wanted: &dyn Fn(&BugInstance) -> bool) {
        let old = self.old;
        let mut groups = TreeMap::<usize, VecDeque<usize>>::default();
        for (index, bug) in old.iter().enumerate() {
            if !self.matches.is_old_matched[index] && is_wanted(bug) {
                groups.get_or_insert_default(index, |key| compare(bug, old[key])).push_back(index);
            }
        }
        for (index, bug) in self.new.iter().enumerate() {
            if self.matches.old_of_new[index].is_some() {
                continue;
            }
            let Some(group) = groups.get_mut(|key| compare(bug, old[key])) else { continue };
            let Some(position) = group.iter().position(|&old| self.can_live_on(self.old[old])) else {
                continue;
            };
            let found = group.remove(position);
            if group.is_empty() {
                groups.remove(|key| compare(bug, old[key]));
            }
            self.matches.old_of_new[index] = found;
            if let Some(found) = found {
                self.matches.is_old_matched[found] = true;
            }
        }
    }

    fn can_live_on(&self, bug: &BugInstance) -> bool {
        const MAX_RESURRECTION: i64 = 90;
        let is_long_gone = || {
            bug.history.is_removed_by_change
                && self.sequence - bug.history.last > MAX_RESURRECTION
        };
        !bug.history.is_dead() || !self.resurrects_nothing && !is_long_gone()
    }

    /// `MovedClassMap`: from the names of new classes to those of removed ones with the same simple
    /// name.
    fn moved_classes(&self) -> Renames {
        let (before, after) = (classes_of(self.old), classes_of(self.new));
        let mut removed = JavaHashMap::for_set_copy(before.len());
        removed.extend(before.keys().map(|name| (name.clone(), ())));
        removed.retain(|name, _| !after.contains_key(name));
        let removed: HashMap<String, &String> =
            removed.keys().map(|name| (short_name(name), name)).collect();
        let added = after.keys().filter(|name| !before.contains_key(name));
        let moved = added.filter_map(|name| {
            removed.get(&short_name(name)).map(|old| (name.clone(), (*old).clone()))
        });
        Renames(moved.collect())
    }
}

fn classes_of(bugs: &[&BugInstance]) -> JavaHashMap<String, ()> {
    let mut classes = JavaHashMap::new();
    for annotation in bugs.iter().flat_map(|bug| &bug.annotations) {
        if let BugAnnotation::Class(class) = annotation {
            classes.insert(class.class_name.clone(), ());
        }
    }
    classes
}

fn short_name(class: &str) -> String {
    let name = class.rsplit_once('.').map_or(class, |(_, name)| name);
    name.to_lowercase().replace('+', "$")
}
