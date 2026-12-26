//! Ports of `TextUIBugReporter.printBug` and `EmacsBugReporter.printBug`: one line for each bug.

use crate::bugs::{BugAnnotation, BugInstance, Catalog};
use crate::java::LINE_END;
use crate::project::SourceFinder;

const OTHER_CATEGORY: &str = "X";

pub fn text_line(bug: &BugInstance, long_bug_codes: bool) -> String {
    text_line_with(bug, long_bug_codes, false)
}

/// With the first and the last version, if wanted.
pub fn text_line_with(bug: &BugInstance, long_bug_codes: bool, shows_history: bool) -> String {
    let mut start = text_line_start(bug, long_bug_codes);
    if shows_history {
        start.push_str(&format!("{} {} ", bug.history.first, bug.history.last));
    }
    let message = bug.message_with_code().replace('\n', " ");
    let place = BugAnnotation::SourceLine(bug.primary_source_line().clone()).message();
    format!("{start}{message}  {place}{LINE_END}")
}

/// What does not depend on the classes in the bug.
pub fn text_line_start(bug: &BugInstance, long_bug_codes: bool) -> String {
    let priority = priority_letter(bug.priority).map(|c| format!("{c} ")).unwrap_or_default();
    let category = Catalog::get().category_abbreviation(&bug.pattern.category);
    let category = category.unwrap_or(OTHER_CATEGORY);
    let code = if long_bug_codes { format!("{} ", bug.pattern.kind) } else { String::new() };
    format!("{priority}{category} {code}")
}

/// Panics on a priority below experimental, where the original throws.
pub fn emacs_line(bug: &BugInstance, sources: &SourceFinder) -> String {
    let line = bug.primary_source_line();
    let path = sources.find(line).unwrap_or_else(|| line.source_path());
    let priority = priority_letter(bug.priority).expect("a valid priority");
    let (start, end) = line.lines;
    format!("{path}:{start}:{end} {} ({priority}) {LINE_END}", bug.message_with_code())
}

fn priority_letter(priority: i32) -> Option<char> {
    Some(match priority {
        1 => 'H',
        2 => 'M',
        3 => 'L',
        4 => 'E',
        _ => return None,
    })
}
