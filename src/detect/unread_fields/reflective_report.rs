//! Reports for fields that are used through handles and updaters.

use std::rc::Rc;

use super::inner_classes::{unread_kind, unread_priority, unused_kind};
use super::reflective_access::ReflectiveAccesses;
use super::report::{Declared, Fields, Report};
use crate::analysis::MemberId;
use crate::bugs::{BugAnnotation, BugInstance, BugReporter, SourceLine, NORMAL_PRIORITY};

/// Leaves only the fields without such uses for the other reports.
pub(super) fn report(
    report: &Report,
    accesses: &ReflectiveAccesses,
    fields: &mut Fields,
    bugs: &mut BugReporter,
) {
    let uses = report.uses;
    let unused = accesses.unused_accessors();
    for (id, lines) in unused.iter() {
        let Some((declared, reflective)) = find(report, fields, id) else { continue };
        if uses.of_serializable_or_native_classes.contains(id) || id.name.contains("class$") {
            continue;
        }
        for line in lines {
            let priority = NORMAL_PRIORITY + reflective;
            let mut bug = at_line(report.bug(unused_kind(declared), priority, id), line);
            declared.lower_if_deprecated(&mut bug);
            bugs.report(bug);
        }
    }
    for (id, line) in accesses.never_written() {
        let Some((declared, reflective)) = find(report, fields, id) else { continue };
        if !uses.of_native_classes.contains(id) && !uses.written.contains(id) {
            let priority = NORMAL_PRIORITY + reflective + i32::from(!declared.field.is_reference());
            bugs.report(at_line(report.bug(unwritten_kind(declared), priority, id), line));
        }
    }
    for (id, line) in accesses.never_read() {
        let Some((declared, reflective)) = find(report, fields, id) else { continue };
        if uses.read.contains(id)
            || uses.of_serializable_or_native_classes.contains(id)
            || id.name.contains("class$")
            || declared.is_read_by_framework
            || id.name.to_lowercase().contains("guardian")
        {
            continue;
        }
        let priority = unread_priority(declared, reflective);
        bugs.report(at_line(report.bug(unread_kind(declared), priority, id), line));
    }
    fields.retain(|id, _| !accesses.is_accessed(id) && !unused.contains_key(id));
}

pub(super) fn unwritten_kind(declared: &Declared) -> &'static str {
    match declared.is_open() {
        true => "UWF_UNWRITTEN_PUBLIC_OR_PROTECTED_FIELD",
        false => "UWF_UNWRITTEN_FIELD",
    }
}

/// The field, and 1 if its class is used reflectively.
fn find<'f>(report: &Report, fields: &'f Fields, id: &Rc<MemberId>) -> Option<(&'f Declared, i32)> {
    let declared = fields.get(id).filter(|_| id.is_resolved)?;
    Some((declared, i32::from(report.is_reflective(&id.class))))
}

fn at_line(mut bug: BugInstance, line: &SourceLine) -> BugInstance {
    bug.annotations.push(BugAnnotation::SourceLine(line.clone()));
    bug
}
