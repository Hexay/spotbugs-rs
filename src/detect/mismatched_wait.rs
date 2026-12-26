//! Port of `FindMismatchedWaitOrNotify`: `wait` or `notify` on an object that is not locked.

use super::context::{ClassContext, ACC_PUBLIC};
use super::method_context::MethodContext;
use super::monitor_calls::MonitorCall;
use crate::bugs::{BugAccumulator, BugReporter, LOW_PRIORITY, NORMAL_PRIORITY};
use crate::classfile::instructions::op;
use crate::classfile::reader;
use crate::dataflow::Result;

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> reader::Result<()> {
    for method in class.methods_with_code() {
        if method.has_opcode(&[op::MONITORENTER]) && method.has_opcode(&[op::INVOKEVIRTUAL]) {
            // TODO: log the errors.
            let _ = analyze(&method, bugs);
        }
    }
    Ok(())
}

fn analyze(method: &MethodContext, bugs: &mut BugReporter) -> Result<()> {
    let analyses = method.analyses()?;
    let cfg = &analyses.cfg;
    let numbers = analyses.value_numbers()?;
    let locks = analyses.locks()?;
    let mut found = BugAccumulator::default();
    for at in cfg.locations() {
        let instruction = cfg.code.instruction(at.handle);
        let call = MonitorCall::of(instruction).filter(|_| instruction.opcode == op::INVOKEVIRTUAL);
        let Some(call) = call else { continue };
        let values = numbers.at(at)?;
        if !values.frame.is_valid() {
            continue;
        }
        let object = *values.frame.stack_value(instruction.consumed() - 1)?;
        let locks = locks.at(at)?;
        let mut locked = values.frame.slots().iter().filter(|value| locks.is_locked(**value));
        if locks.count(object.number) != 0 || locked.any(|v| values.might_be_same(object, *v)) {
            continue;
        }
        let kind = match call {
            MonitorCall::Wait => "MWN_MISMATCHED_WAIT",
            MonitorCall::Notify => "MWN_MISMATCHED_NOTIFY",
        };
        // Callers may lock the object for other methods.
        let is_public = method.method.access & ACC_PUBLIC != 0;
        let priority = if is_public { NORMAL_PRIORITY } else { LOW_PRIORITY };
        let bug = method.method_gen_bug(kind, priority, cfg);
        found.add(bug, method.source_line_of(cfg, at), bugs);
    }
    found.report(bugs);
    Ok(())
}
