//! Port of `WaitInLoop`: `wait` outside a loop, and `notify` instead of `notifyAll`.

use super::context::ClassContext;
use crate::bugs::{BugReporter, LOW_PRIORITY, NORMAL_PRIORITY};
use crate::classfile::instructions::{op, Instructions};
use crate::classfile::reader::Result;
use crate::classfile::MemberRef;

struct Wait {
    pc: usize,
    kind: &'static str,
    has_timeout: bool,
}

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    for method in class.methods_with_code() {
        let mut first_wait: Option<Wait> = None;
        let mut last_notify = None;
        // The first instruction that a jump after the wait goes to.
        let mut earliest_jump = i64::MAX;
        for instruction in Instructions::new(&method.code.bytecode) {
            let instruction = instruction?;
            if matches!(instruction.opcode, op::INVOKEVIRTUAL | op::INVOKEINTERFACE) {
                let called = class.class.constants.member(instruction.index())?;
                if called.name == "notify" && called.descriptor == "()V" {
                    last_notify = Some(instruction.pc);
                }
                if let Some(kind) = wait_kind(called).filter(|_| first_wait.is_none()) {
                    let has_timeout = called.descriptor != "()V";
                    first_wait = Some(Wait { pc: instruction.pc, kind, has_timeout });
                    earliest_jump = instruction.pc as i64 + 1;
                }
            } else if instruction.opcode != op::JSR && instruction.opcode != op::JSR_W {
                let target = instruction.branch_target().unwrap_or(i64::MAX);
                earliest_jump = earliest_jump.min(target);
            }
        }
        if let Some(wait) = first_wait.filter(|w| (w.pc as i64) < earliest_jump) {
            let priority = if wait.has_timeout { LOW_PRIORITY } else { NORMAL_PRIORITY };
            bugs.report(method.bug_at(wait.kind, priority, wait.pc));
        }
        if let Some(pc) = last_notify {
            bugs.report(method.bug_at("NO_NOTIFY_NOT_NOTIFYALL", LOW_PRIORITY, pc));
        }
    }
    Ok(())
}

/// The descriptors are those of the original, including the ones no real method has.
fn wait_kind(called: MemberRef) -> Option<&'static str> {
    match (called.name, called.descriptor) {
        ("wait", "()V" | "(J)V" | "(JI)V") => Some("WA_NOT_IN_LOOP"),
        ("await", "()V" | "(JLjava/util/concurrent/TimeUnit;)V")
        | ("awaitNanos", "(J)V")
        | ("awaitUninterruptibly", "()V")
        | ("awaitUntil", "(Ljava/util/Date;)V")
            if called.class == "java/util/concurrent/locks/Condition" =>
        {
            Some("WA_AWAIT_NOT_IN_LOOP")
        }
        _ => None,
    }
}
