//! Port of `FindBadEndOfStreamCheck`: testing the result of `read()` after casting it.

use super::context::ClassContext;
use super::method_context::MethodContext;
use crate::analysis::MemberId;
use crate::bugs::{
    BugAccumulator, BugAnnotation, BugInstance, BugReporter, IntAnnotation, StringAnnotation,
    NORMAL_PRIORITY,
};
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::stack::{Constant, ItemRef, OpcodeStack};

/// The last cast of a byte or character that was read.
pub struct Cast {
    result: ItemRef,
    read: MemberId,
}

/// The original keeps the last cast between methods and classes.
pub fn visit(
    last_cast: &mut Option<Cast>,
    class: &ClassContext,
    bugs: &mut BugReporter,
) -> Result<()> {
    let mut found = BugAccumulator::default();
    for method in class.methods_with_code() {
        let mut scan = method.stack_scan();
        while let Some(at) = scan.next()? {
            if matches!(at.opcode(), op::I2B | op::I2C) {
                let read = scan.stack.item(0).borrow().returned_by().cloned();
                if let Some(read) = read.filter(is_file_read) {
                    scan.finish_instruction();
                    *last_cast = Some(Cast { result: scan.stack.item(0), read });
                }
                continue;
            }
            let Some(cast) = &*last_cast else { continue };
            if let Some(compared) = compared_value(at.opcode(), &scan.stack, &cast.result) {
                let line = method.accumulated_line_at(at.instruction.pc);
                found.add(describe(&method, cast, compared), line, bugs);
            }
        }
    }
    found.report(bugs);
    Ok(())
}

/// The end-of-stream value that a branch compares the cast result with.
fn compared_value(opcode: u8, stack: &OpcodeStack, cast: &ItemRef) -> Option<i32> {
    let is_cast = |offset| stack.item(offset) == *cast;
    let is_int = |offset, value| {
        stack.item(offset).borrow().constant == Some(Constant::Int(value))
    };
    let (is_match, value) = match opcode {
        op::IF_ICMPEQ | op::IF_ICMPNE => {
            (if is_cast(1) { is_int(0, -1) } else { is_cast(0) && is_int(1, -1) }, -1)
        }
        op::IFGE | op::IFLT => (is_cast(0), 0),
        op::IF_ICMPLE | op::IF_ICMPGT => (is_cast(0) && is_int(1, 0), 0),
        _ => return None,
    };
    is_match.then_some(value)
}

fn describe(method: &MethodContext, cast: &Cast, value: i32) -> BugInstance {
    let mut bug = method.bug("EOS_BAD_END_OF_STREAM_CHECK", NORMAL_PRIORITY);
    let kind = if &*cast.result.borrow().signature == "B" { "byte" } else { "char" };
    let read = method.class.called_method(cast.read.as_ref(), cast.read.is_static);
    bug.annotations.extend([
        BugAnnotation::Method(read),
        BugAnnotation::String(StringAnnotation::from_raw(kind)),
        BugAnnotation::Int(IntAnnotation { value, role: IntAnnotation::DEFAULT_ROLE }),
    ]);
    bug
}

fn is_file_read(method: &MemberId) -> bool {
    method.name == "read" && matches!(&*method.class, "java/io/FileInputStream" | "java/io/FileReader")
}
