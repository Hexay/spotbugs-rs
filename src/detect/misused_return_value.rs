//! Port of `BadUseOfReturnValue`: `indexOf` compared with 0, `readLine` only compared with null.

use super::context::ClassContext;
use crate::bugs::{BugAccumulator, BugReporter, LOW_PRIORITY, NORMAL_PRIORITY};
use crate::classfile::instructions::{op, Instruction};
use crate::classfile::reader::Result;
use crate::classfile::MemberRef;

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    for method in class.methods_with_code() {
        let mut found = BugAccumulator::default();
        let mut previous: Option<MemberRef> = None;
        for instruction in method.instructions() {
            let instruction = instruction?;
            if let Some((kind, priority)) = previous.and_then(|p| misuse(&p, &instruction)) {
                let line = method.accumulated_line_at(instruction.pc);
                found.add(method.bug(kind, priority), line, bugs);
            }
            let is_virtual = instruction.opcode == op::INVOKEVIRTUAL;
            previous = if is_virtual { Some(method.member(&instruction)?) } else { None };
        }
        found.report(bugs);
    }
    Ok(())
}

fn misuse(called: &MemberRef, next: &Instruction) -> Option<(&'static str, i32)> {
    const IFGT: u8 = 0x9D;
    match (called.name, called.descriptor, next.opcode) {
        ("indexOf", "(Ljava/lang/String;)I", op::IFLE | IFGT)
            if called.class == "java/lang/String" =>
        {
            Some(("RV_CHECK_FOR_POSITIVE_INDEXOF", LOW_PRIORITY))
        }
        ("readLine", "()Ljava/lang/String;", op::IFNULL | op::IFNONNULL)
            if called.class.starts_with("java/io") && called.class != "java/io/LineNumberReader"
                || called.class.starts_with("javax/imageio/stream") =>
        {
            Some(("RV_DONT_JUST_NULL_CHECK_READLINE", NORMAL_PRIORITY))
        }
        _ => None,
    }
}
