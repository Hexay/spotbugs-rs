//! Port of `FindTwoLockWait`: `wait` with two locks held, of which it only releases one.

use super::context::{ClassContext, ACC_SYNCHRONIZED};
use super::method_context::MethodContext;
use super::monitor_calls::MonitorCall;
use crate::bugs::{BugAnnotation, BugInstance, BugReporter, SourceLine, HIGH_PRIORITY};
use crate::classfile::instructions::op;
use crate::classfile::reader;
use crate::dataflow::Result;

const NOTIFICATION_ROLE: &str = "SOURCE_NOTIFICATION_DEADLOCK";

#[derive(Default)]
struct Found {
    waits: Vec<BugInstance>,
    notifications: Vec<SourceLine>,
}

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> reader::Result<()> {
    let mut found = Found::default();
    for method in class.methods_with_code() {
        if may_wait_with_two_locks(&method)? {
            // TODO: log the errors of building the graph; the original hides the others.
            let _ = analyze(&method, &mut found);
        }
    }
    for mut bug in found.waits {
        let lines = found.notifications.iter().cloned();
        bug.annotations.extend(lines.map(BugAnnotation::SourceLine));
        bugs.report(bug);
    }
    Ok(())
}

fn may_wait_with_two_locks(method: &MethodContext) -> reader::Result<bool> {
    let mut locks = usize::from(method.method.access & ACC_SYNCHRONIZED != 0);
    let mut has_call = false;
    for instruction in method.instructions() {
        let instruction = instruction?;
        match instruction.opcode {
            op::MONITORENTER => locks += 1,
            op::INVOKEVIRTUAL => {
                let name = method.member(&instruction)?.name;
                has_call |= name == "wait" || name.starts_with("notify");
            }
            _ => {}
        }
    }
    Ok(locks >= 2 && has_call)
}

fn analyze(method: &MethodContext, found: &mut Found) -> Result<()> {
    let analyses = method.analyses()?;
    let cfg = &analyses.cfg;
    let locks = analyses.locks()?;
    for at in cfg.locations() {
        let Some(call) = MonitorCall::of(cfg.code.instruction(at.handle)) else { continue };
        if locks.at(at)?.locked_count() < 2 {
            continue;
        }
        let line = method.source_line_of(cfg, at);
        match call {
            MonitorCall::Wait => {
                let mut bug = method.method_gen_bug("TLW_TWO_LOCK_WAIT", HIGH_PRIORITY, cfg);
                bug.annotations.push(BugAnnotation::SourceLine(line));
                found.waits.push(bug);
            }
            MonitorCall::Notify => {
                found.notifications.push(SourceLine { role: NOTIFICATION_ROLE, ..line });
            }
        }
    }
    Ok(())
}
