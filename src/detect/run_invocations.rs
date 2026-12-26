//! Port of `FindRunInvocations`: calling `run` on a thread instead of `start`.

use super::context::ClassContext;
use crate::bugs::{BugAccumulator, BugReporter, HIGH_PRIORITY, NORMAL_PRIORITY};
use crate::classfile::instructions::{op, Instructions};
use crate::classfile::reader::Result;

const THREAD: &str = "java/lang/Thread";

// The original means to skip the last call in `main`, but compares its position with the length
// of the Code attribute, which is always larger.
pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    for method in class.methods_with_code() {
        let mut found = BugAccumulator::default();
        for instruction in Instructions::new(&method.code.bytecode) {
            let instruction = instruction?;
            if !matches!(instruction.opcode, op::INVOKEVIRTUAL | op::INVOKEINTERFACE) {
                continue;
            }
            let called = class.class.constants.member(instruction.index())?;
            if called.descriptor != "()V"
                || !class.shared.classes.is_subtype(called.class, THREAD)
                || !matches!(called.name, "start" | "run")
            {
                continue;
            }
            if called.name == "start" {
                break;
            }
            let priority = if called.class == THREAD { NORMAL_PRIORITY } else { HIGH_PRIORITY };
            let line = method.accumulated_line_at(instruction.pc);
            found.add(method.bug("RU_INVOKE_RUN", priority), line, bugs);
        }
        found.report(bugs);
    }
    Ok(())
}
