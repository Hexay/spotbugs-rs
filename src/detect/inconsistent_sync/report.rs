//! Port of `FindInconsistentSync2.report` and `InconsistentSyncWarningProperty`.

use super::field_stats::FieldStats;
use super::Fields;
use crate::analysis::MemberId;
use crate::bugs::{
    warning_properties, BugAnnotation, BugInstance, BugReporter, IntAnnotation, SourceLine,
    WarningProperties, NORMAL_PRIORITY,
};
use crate::detect::context::Shared;

const WRITE_BIAS: i32 = 2;
const UNLOCKED_FACTOR: f64 = 1.6;
const MIN_LOCKED_PERCENT: i32 = 50;

warning_properties! {
    "edu.umd.cs.findbugs.detect.InconsistentSyncWarningProperty";
    MANY_BIASED_UNLOCKED "MANY_BIASED_UNLOCKED" FalsePositive
    NEVER_WRITTEN "NEVER_WRITTEN" FalsePositive
    NEVER_READ "NEVER_READ" FalsePositive
    NO_LOCAL_LOCKS "NO_LOCAL_LOCKS" FalsePositive
    BELOW_MIN_SYNC_PERCENT "BELOW_MIN_SYNC_PERCENT" FalsePositive
    ONLY_UNSYNC_IN_GETTERS "ONLY_UNSYNC_IN_GETTERS" Lower
    ANNOTATED_AS_GUARDED_BY_THIS "ANNOTATED_AS_GUARDED_BY_THIS" RaiseToAtLeastNormal
    MUTABLE_SERVLET_FIELD "MUTABLE_SERVLET_FIELD" RaiseToAtLeastNormal
    ANNOTATED_AS_THREAD_SAFE "ANNOTATED_AS_THREAD_SAFE" Raise
}

pub fn report(fields: &mut Fields, shared: &Shared, bugs: &mut BugReporter) {
    for (field, stats) in fields.0.iter() {
        if let Some(bug) = check(field, stats, shared) {
            bugs.report(bug);
        }
    }
}

fn check(field: &MemberId, stats: &FieldStats, shared: &Shared) -> Option<BugInstance> {
    let lines = stats.lines.as_ref()?;
    let annotations = &shared.jcip_annotations;
    let is_guarded = annotations.is_guarded_by_this(field);
    let FieldStats { locked, unlocked, is_servlet, .. } = *stats;
    let is_never_locked = !is_guarded && locked.total() == 0 && !is_servlet;
    let is_never_written = locked.writes + unlocked.writes == 0;
    if annotations.has(&field.class, "NotThreadSafe")
        || unlocked.total() == 0
        || is_never_locked
        || is_servlet && is_never_written
    {
        return None;
    }

    let mut properties = WarningProperties::default();
    let mut add_if = |condition: bool, property| {
        if condition {
            properties.add(property);
        }
    };
    add_if(is_guarded, ANNOTATED_AS_GUARDED_BY_THIS);
    add_if(annotations.has(&field.class, "ThreadSafe"), ANNOTATED_AS_THREAD_SAFE);
    add_if(is_mostly_unlocked(stats) && !is_servlet, MANY_BIASED_UNLOCKED);
    add_if(is_never_written, NEVER_WRITTEN);
    add_if(locked.reads + unlocked.reads == 0, NEVER_READ);
    add_if(!stats.has_local_lock, NO_LOCAL_LOCKS);
    let total = locked.total() + unlocked.total();
    add_if(100 * locked.total() / total < MIN_LOCKED_PERCENT, BELOW_MIN_SYNC_PERCENT);
    add_if(stats.getter_accesses >= unlocked.total(), ONLY_UNSYNC_IN_GETTERS);
    add_if(is_servlet, MUTABLE_SERVLET_FIELD);

    let kind = match (is_servlet, is_guarded) {
        (true, _) => "MSF_MUTABLE_SERVLET_FIELD",
        (_, true) => "IS_FIELD_NOT_GUARDED",
        _ => "IS2_INCONSISTENT_SYNC",
    };
    let mut bug = BugInstance::new(kind, NORMAL_PRIORITY);
    bug.annotations.extend(stats.annotations.iter().cloned());
    if !is_servlet {
        // The original counts null checks without a lock twice here.
        let value = 100 * locked.total() / (total + unlocked.null_checks);
        let role = IntAnnotation::SYNC_PERCENT_ROLE;
        bug.annotations.push(BugAnnotation::Int(IntAnnotation { value, role }));
    }
    properties.decorate(&mut bug, shared.is_relaxed);
    let mut add_lines = |lines: &[SourceLine], role| {
        let lines = lines.iter().map(|line| SourceLine { role, ..line.clone() });
        bug.annotations.extend(lines.map(BugAnnotation::SourceLine));
    };
    add_lines(&lines.unlocked, SourceLine::UNSYNC_ACCESS_ROLE);
    add_lines(&lines.locked, SourceLine::SYNC_ACCESS_ROLE);
    Some(bug)
}

/// Accesses without a lock count more, and writes more than reads.
fn is_mostly_unlocked(stats: &FieldStats) -> bool {
    let FieldStats { locked, unlocked, .. } = *stats;
    let extra = if unlocked.writes > 0 { locked.null_checks } else { 0 };
    let biased_locked = locked.reads + WRITE_BIAS * (locked.writes + locked.null_checks + extra);
    let biased_unlocked = unlocked.reads + WRITE_BIAS * unlocked.writes;
    unlocked.reads > 0
        && (UNLOCKED_FACTOR * f64::from(biased_unlocked - 1)) as i32 > biased_locked
}
