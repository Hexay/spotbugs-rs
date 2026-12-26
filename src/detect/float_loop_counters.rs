//! Port of `DontUseFloatsAsLoopCounters`.

use super::context::ClassContext;
use crate::bugs::{BugReporter, NORMAL_PRIORITY};
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    for method in class.methods_with_code() {
        let mut scan = method.stack_scan();
        while let Some(at) = scan.next()? {
            if !matches!(at.opcode(), op::GOTO | op::GOTO_W) || !steps_float(at.previous) {
                continue;
            }
            let target = at.instruction.branch_target().and_then(|t| usize::try_from(t).ok());
            let Some(start) = target.filter(|target| *target < at.instruction.pc) else { continue };
            if tests_float(&method.code.bytecode[start..]) == Some(true) {
                bugs.report(method.bug_at("FL_FLOATS_AS_LOOP_COUNTERS", NORMAL_PRIORITY, start));
            }
        }
    }
    Ok(())
}

/// Adds to or subtracts from a float or double and stores it.
fn steps_float([last, second_last, ..]: [u8; 4]) -> bool {
    matches!(last, 0x38 | 0x39 | 0x43..=0x4A)
        && matches!(second_last, op::FADD | op::FSUB | op::DADD | op::DSUB)
}

/// Loads a float or double, compares it with a constant and branches.
fn tests_float(code: &[u8]) -> Option<bool> {
    let load = match code.first()? {
        0x17 | 0x18 => 2,
        0x22..=0x29 => 1,
        _ => return None,
    };
    let constant = match code.get(load)? {
        // fconst_1, fconst_2, dconst_1
        0x0C | 0x0D | 0x0F => 1,
        &op::LDC => 2,
        0x13 | 0x14 => 3,
        _ => return None,
    };
    let compare = load + constant;
    let is_compared = matches!(code.get(compare)?, &(op::FCMPL..=op::DCMPG));
    let branches = matches!(code.get(compare + 1)?, 0x99..=0xA8 | 0xC6..=0xC9);
    Some(is_compared && branches)
}
