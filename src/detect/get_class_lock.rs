//! Port of `SynchronizeOnClassLiteralNotGetClass`: `synchronized (getClass())`.

use super::context::{ClassContext, ACC_FINAL, ACC_STATIC};
use super::method_context::MethodContext;
use crate::bugs::{bounded_priority, BugInstance, BugReporter, LOW_PRIORITY, NORMAL_PRIORITY};
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::stack::At;

/// How many instructions of `synchronized (getClass())` came right before an instruction.
#[derive(Default)]
pub struct Matched(u8);

/// The original keeps the state between methods and classes.
pub fn visit(matched: &mut Matched, class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    if class.class.access & ACC_FINAL != 0 {
        return Ok(());
    }
    for method in class.methods_with_code().filter(|m| m.method.access & ACC_STATIC == 0) {
        let mut pending: Option<BugInstance> = None;
        let mut uses_static_field = false;
        let mut scan = method.stack_scan();
        while let Some(at) = scan.next()? {
            if pending.is_none() {
                if matched.0 == 4 {
                    uses_static_field = false;
                    if at.opcode() == op::MONITORENTER {
                        let kind = "WL_USING_GETCLASS_RATHER_THAN_CLASS_LITERAL";
                        pending = Some(method.bug_at(kind, NORMAL_PRIORITY, at.instruction.pc));
                    }
                }
                matched.0 = if is_next(&method, matched.0, &at)? { matched.0 + 1 } else { 0 };
                continue;
            }
            match at.opcode() {
                op::PUTSTATIC | op::GETSTATIC => {
                    uses_static_field |= method.member(&at.instruction)?.class == class.class.name;
                }
                op::MONITOREXIT => {
                    if let Some(mut bug) = pending.take() {
                        let subclasses: Vec<_> = class.direct_subclasses().collect();
                        let reasons = [uses_static_field, !subclasses.is_empty()];
                        let raised = reasons.into_iter().filter(|reason| *reason).count();
                        bug.priority = bounded_priority(LOW_PRIORITY - raised as i32);
                        bug.annotations.extend(subclasses);
                        bugs.report(bug);
                    }
                }
                _ => {}
            }
        }
    }
    Ok(())
}

fn is_next(method: &MethodContext, matched: u8, at: &At) -> Result<bool> {
    Ok(match matched {
        0 => at.opcode() == op::ALOAD_0,
        1 if at.opcode() == op::INVOKEVIRTUAL => {
            let called = method.member(&at.instruction)?;
            (called.name, called.descriptor) == ("getClass", "()Ljava/lang/Class;")
        }
        2 => at.opcode() == op::DUP,
        3 => at.instruction.is_store() && at.opcode() != op::IINC,
        _ => false,
    })
}
