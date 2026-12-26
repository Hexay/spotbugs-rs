//! Port of `FindSleepWithLockHeld`: `Thread.sleep` with a lock held.

use super::context::{ClassContext, ACC_SYNCHRONIZED};
use super::method_context::MethodContext;
use crate::bugs::{BugAccumulator, BugReporter, NORMAL_PRIORITY};
use crate::cfg::Instruction;
use crate::classfile::instructions::op;
use crate::classfile::reader;
use crate::dataflow::Result;

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> reader::Result<()> {
    for method in class.methods_with_code() {
        let locks = method.method.access & ACC_SYNCHRONIZED != 0
            || method.has_opcode(&[op::MONITORENTER]);
        if locks && method.has_opcode(&[op::INVOKESTATIC]) {
            // TODO: log the errors.
            let _ = analyze(&method, bugs);
        }
    }
    Ok(())
}

fn analyze(method: &MethodContext, bugs: &mut BugReporter) -> Result<()> {
    let analyses = method.analyses()?;
    let cfg = &analyses.cfg;
    let locks = analyses.locks()?;
    let mut found = BugAccumulator::default();
    for at in cfg.locations() {
        if is_sleep(cfg.code.instruction(at.handle)) && !locks.at(at)?.locks_nothing() {
            let bug = method.plain_bug("SWL_SLEEP_WITH_LOCK_HELD", NORMAL_PRIORITY);
            found.add(bug, method.source_line_of(cfg, at), bugs);
        }
    }
    found.report(bugs);
    Ok(())
}

fn is_sleep(instruction: &Instruction) -> bool {
    let called = instruction.reference().filter(|_| instruction.opcode == op::INVOKESTATIC);
    called.is_some_and(|called| {
        (called.class, called.name) == ("java/lang/Thread", "sleep")
            && matches!(called.descriptor, "(J)V" | "(JI)V")
    })
}
