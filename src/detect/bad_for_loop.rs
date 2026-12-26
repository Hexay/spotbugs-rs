//! Port of `FindBadForLoop`: a loop that increments a variable other than the one it tests.

use super::context::ClassContext;
use super::method_context::{line_at, MethodContext};
use crate::bugs::{BugReporter, NORMAL_PRIORITY};
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::stack::At;

const ISTORE: u8 = 0x36;
const ISTORE_0: u8 = 0x3B;
const ISTORE_3: u8 = 0x3E;

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    for method in class.methods_with_code() {
        let mut last_stored = -1;
        let mut scan = method.stack_scan();
        while let Some(at) = scan.next()? {
            match at.opcode() {
                ISTORE | ISTORE_0..=ISTORE_3 => {
                    last_stored = at.instruction.register().map_or(-1, i32::from);
                }
                op::IF_ICMPEQ..=op::IF_ICMPLE if scan.stack.depth() >= 2 => {
                    let a = scan.stack.item(0).borrow().register;
                    let b = scan.stack.item(1).borrow().register;
                    let tested = a.max(b);
                    let is_candidate = a.min(b) == -1 && tested > 0 && tested == last_stored;
                    if is_candidate && increments_other(&method, &at, tested) == Some(true) {
                        let pc = at.instruction.pc;
                        bugs.report(method.bug_at("QF_QUESTIONABLE_FOR_LOOP", NORMAL_PRIORITY, pc));
                    }
                }
                _ => {}
            }
        }
    }
    Ok(())
}

/// Looks for `iinc` and `goto` right before the end of the loop.
fn increments_other(method: &MethodContext, at: &At, tested: i32) -> Option<bool> {
    let lines = method.line_numbers()?;
    let pc = at.instruction.pc;
    let end = usize::try_from(at.instruction.branch_target()?).ok()?;
    if end <= pc + 6 {
        return Some(false);
    }
    let code = &method.code.bytecode;
    let &[increment, register, _, jump, high, low] = code.get(end - 6..end)? else { return None };
    if increment != op::IINC || jump != op::GOTO {
        return Some(false);
    }
    let start = end as i64 - 3 + i64::from(i16::from_be_bytes([high, low]));
    let pc_signed = pc as i64;
    let increment_line = line_at(lines, end - 6);
    Some(
        start < pc_signed
            && pc_signed - 8 < start
            && i32::from(register) != tested
            && increment_line < line_at(lines, pc) + 3
            && line_at(lines, end - 7) > increment_line,
    )
}
