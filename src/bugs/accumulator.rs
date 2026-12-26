//! Port of `BugAccumulator`: merges equal bugs of one method into one with several source lines.

use std::collections::HashMap;

use super::{
    bounded_priority, BugAnnotation, BugInstance, BugReporter, SourceLine, LOW_PRIORITY,
    NORMAL_PRIORITY,
};
use crate::java::table_order;

#[derive(Default)]
pub struct BugAccumulator {
    entries: Vec<Entry>,
    last: Option<(BugInstance, SourceLine)>,
    /// The highest number of entries at a time.
    peak: usize,
}

struct Entry {
    bug: BugInstance,
    /// Of the bug when it was added.
    java_hash: i32,
    hash: String,
    priority: i32,
    primary: SourceLine,
    lines: Vec<SourceLine>,
}

impl BugAccumulator {
    pub fn add(&mut self, mut bug: BugInstance, line: SourceLine, reporter: &mut BugReporter) {
        let priority = bug.priority;
        if reporter.keeps_similar_apart {
            // The line is added again later, and lines still merge if the instance hash is equal.
            bug.annotations.push(BugAnnotation::SourceLine(line.clone()));
        } else {
            bug.priority = NORMAL_PRIORITY;
        }
        self.last = Some((bug.clone(), line.clone()));
        if let Some(entry) = self.entries.iter_mut().find(|e| e.bug.is_equal(&bug)) {
            if entry.priority > priority {
                if entry.priority >= LOW_PRIORITY {
                    let lines = std::mem::take(&mut entry.lines);
                    let primary = SourceLine { is_repeated: false, ..entry.primary.clone() };
                    report(bug, entry.priority, primary, lines, reporter);
                }
                entry.priority = priority;
                entry.primary = SourceLine { is_repeated: false, ..line.clone() };
            } else if priority >= LOW_PRIORITY && priority > entry.priority {
                // The original loses the source line here.
                bug.priority = bounded_priority(priority);
                reporter.report(bug);
                self.last = None;
                return;
            }
            entry.add_line(line);
            return;
        }
        let hash = bug.instance_hash();
        if let Some(index) = self.entries.iter().position(|e| e.hash == hash) {
            if self.entries[index].bug.priority <= priority {
                self.entries[index].add_line(line);
                return;
            }
            self.entries.remove(index);
        }
        let java_hash = bug.java_hash();
        let lines = vec![line.clone()];
        self.entries.push(Entry { bug, java_hash, hash, priority, primary: line, lines });
        self.peak = self.peak.max(self.entries.len());
    }

    /// Whether `getLastBugLocation` gives anything.
    pub fn has_last(&self) -> bool {
        self.last.is_some()
    }

    /// `getLastBugLocation`
    pub fn last_line(&self) -> Option<&SourceLine> {
        self.last.as_ref().map(|(_, line)| line)
    }

    /// `forgetLastBug`: takes back the line of the bug that was added last.
    pub fn forget_last(&mut self) {
        let Some((bug, line)) = self.last.take() else { return };
        let Some(index) = self.entries.iter().position(|e| e.bug.is_equal(&bug)) else { return };
        let lines = &mut self.entries[index].lines;
        lines.retain(|l| !l.is_equal(&line));
        if lines.is_empty() {
            self.entries.remove(index);
        }
    }

    pub fn report(self, reporter: &mut BugReporter) {
        self.report_as("", reporter);
    }

    /// For a detector with several accumulators, which the name tells apart.
    pub fn report_as(self, name: &'static str, reporter: &mut BugReporter) {
        let peak = reporter.table_peak(name, self.peak);
        self.report_in_order(peak, reporter);
    }

    /// For a detector that creates a new accumulator each time.
    pub fn report_unshared(self, reporter: &mut BugReporter) {
        let peak = self.peak;
        self.report_in_order(peak, reporter);
    }

    fn report_in_order(self, peak: usize, reporter: &mut BugReporter) {
        for entry in self.into_ordered(peak) {
            report(entry.bug, entry.priority, entry.primary, entry.lines, reporter);
        }
    }

    fn into_ordered(self, peak: usize) -> impl Iterator<Item = Entry> {
        let hashes: Vec<i32> = self.entries.iter().map(|entry| entry.java_hash).collect();
        let mut entries: Vec<Option<Entry>> = self.entries.into_iter().map(Some).collect();
        table_order(&hashes, peak).into_iter().filter_map(move |index| entries[index].take())
    }

    /// For a detector that uses the object for a source line in several bugs of one class. In the
    /// original, a line that is another occurrence in one of them becomes that in all of them.
    pub fn report_with_shared_lines(self, reporter: &mut BugReporter) {
        let merge = |entry: Entry| merge(entry.bug, entry.priority, entry.primary, entry.lines);
        let peak = reporter.table_peak("", self.peak);
        let mut bugs: Vec<BugInstance> = self.into_ordered(peak).map(merge).collect();
        let method_of = |bug: &BugInstance| {
            bug.annotations.iter().find_map(|annotation| match annotation {
                BugAnnotation::Method(method) => {
                    Some((method.name.clone(), method.signature.clone()))
                }
                _ => None,
            })
        };
        // By line, the first bug that has it as another occurrence.
        let mut repeated = HashMap::new();
        for (index, bug) in bugs.iter().enumerate() {
            for annotation in &bug.annotations {
                match annotation {
                    BugAnnotation::SourceLine(line)
                        if line.role == SourceLine::ANOTHER_INSTANCE_ROLE =>
                    {
                        repeated.entry((method_of(bug), line.bytecode)).or_insert(index);
                    }
                    _ => {}
                }
            }
        }
        for (index, bug) in bugs.iter_mut().enumerate() {
            let method = method_of(bug);
            for annotation in &mut bug.annotations {
                if let BugAnnotation::SourceLine(line) = annotation {
                    if let Some(&since) = repeated.get(&(method.clone(), line.bytecode)) {
                        line.role_when_found = (since > index).then_some(line.role);
                        line.role = SourceLine::ANOTHER_INSTANCE_ROLE;
                    }
                }
            }
        }
        bugs.into_iter().for_each(|bug| reporter.report(bug));
    }
}

impl Entry {
    fn add_line(&mut self, line: SourceLine) {
        if !self.lines.iter().any(|l| l.is_equal(&line)) {
            self.lines.push(line);
        }
    }
}

fn report(
    bug: BugInstance,
    priority: i32,
    primary: SourceLine,
    lines: Vec<SourceLine>,
    reporter: &mut BugReporter,
) {
    reporter.report(merge(bug, priority, primary, lines));
}

fn merge(
    mut bug: BugInstance,
    priority: i32,
    primary: SourceLine,
    lines: Vec<SourceLine>,
) -> BugInstance {
    bug.priority = bounded_priority(priority);
    let mut seen = vec![primary.lines.0];
    bug.annotations.push(BugAnnotation::SourceLine(primary));
    for mut line in lines {
        if !seen.contains(&line.lines.0) {
            seen.push(line.lines.0);
            line.role = SourceLine::ANOTHER_INSTANCE_ROLE;
            bug.annotations.push(BugAnnotation::SourceLine(line));
        }
    }
    bug
}
