//! Port of `AtomicityProblem`: `put` after a separate check of a `ConcurrentHashMap`.

use super::context::ClassContext;
use crate::bugs::{BugAnnotation, BugReporter, LOW_PRIORITY, NORMAL_PRIORITY};
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;

const MAP: &str = "java/util/concurrent/ConcurrentHashMap";

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    if !class.class.constants.mentions_class(MAP) {
        return Ok(());
    }
    for method in class.methods_with_code() {
        // The end of the code that the last check guards, and the priority of a bug there.
        let mut check: Option<(i64, i32)> = None;
        let mut scan = method.stack_scan();
        while let Some(at) = scan.next()? {
            let (name, priority) = match at.opcode() {
                op::IFEQ => ("containsKey", LOW_PRIORITY),
                op::IFNE => ("containsKey", NORMAL_PRIORITY),
                op::IFNULL => ("get", LOW_PRIORITY),
                op::IFNONNULL => ("get", NORMAL_PRIORITY),
                op::INVOKEVIRTUAL | op::INVOKEINTERFACE => {
                    let called = class.class.constants.member(at.instruction.index())?;
                    let Some((end, priority)) = check else { continue };
                    let is_guarded = (at.instruction.pc as i64) < end;
                    if !is_guarded || (called.class, called.name) != (MAP, "put") {
                        continue;
                    }
                    let kind = "AT_OPERATION_SEQUENCE_ON_CONCURRENT_ABSTRACTION";
                    let mut bug = method.bug(kind, priority);
                    let line = method.source_line_at(at.instruction.pc);
                    bug.annotations.extend([
                        class.type_annotation(&format!("L{MAP};")),
                        method.called_method(&at, &scan.stack)?,
                        BugAnnotation::SourceLine(line),
                    ]);
                    bugs.report(bug);
                    continue;
                }
                _ => continue,
            };
            let tested = scan.stack.item(0);
            let tested = tested.borrow();
            if tested.returned_by().is_some_and(|m| m.class == MAP && m.name == name) {
                check = at.instruction.branch_target().map(|end| (end, priority));
            }
        }
    }
    Ok(())
}
