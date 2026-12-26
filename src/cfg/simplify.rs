//! Port of `BetterCFGBuilder2.optimize`: replaces some instructions by simpler ones.

use std::rc::Rc;

use super::instruction::{Handle, Instruction, NONNULL2Z, NULL2Z};
use super::method_code::MethodCode;
use crate::analysis::{Accessed, MemberId};
use crate::classfile::instructions::op;

/// `accessed` tells what an `access$` method does.
pub fn simplify(code: &mut MethodCode, accessed: impl Fn(&MemberId) -> Option<Accessed>) {
    for handle in code.handles() {
        // The original keeps looking at the instruction that it may have replaced already.
        let instruction = code.instruction(handle).clone();
        match instruction.opcode {
            op::INVOKESTATIC => inline_access(code, handle, &instruction, &accessed),
            _ if instruction.is_if() => {
                if instruction.target() == code.next(handle) {
                    let pop = if instruction.consumed() == 1 { op::POP } else { op::POP2 };
                    code.replace(handle, Instruction::simple(pop));
                }
                if matches!(instruction.opcode, op::IFNULL | op::IFNONNULL)
                    && !merge_null_test(code, handle, &instruction)
                {
                    break;
                }
            }
            op::ACONST_NULL => simplify_null_comparison(code, handle),
            _ => {}
        }
    }
}

fn inline_access(
    code: &mut MethodCode,
    handle: Handle,
    call: &Instruction,
    accessed: impl Fn(&MemberId) -> Option<Accessed>,
) {
    let Some(called) = call.member().filter(|called| called.name.starts_with("access$")) else {
        return;
    };
    let replacement = match accessed(called) {
        Some(Accessed::Field(field)) => {
            let opcode = match (field.is_static, called.descriptor.ends_with('V')) {
                (true, true) => op::PUTSTATIC,
                (true, false) => op::GETSTATIC,
                (false, true) => op::PUTFIELD,
                (false, false) => op::GETFIELD,
            };
            Instruction::on_member(opcode, Rc::new(field))
        }
        Some(Accessed::Method(method)) => {
            let opcode = if method.is_static { op::INVOKESTATIC } else { op::INVOKESPECIAL };
            Instruction::on_member(opcode, Rc::new(method))
        }
        None => return,
    };
    code.replace(handle, replacement);
}

/// Turns `x == null ? 1 : 0` and the like into one instruction. The original gives up on the rest
/// of the method if it ends too early; then the result is false.
fn merge_null_test(code: &mut MethodCode, handle: Handle, test: &Instruction) -> bool {
    let Some(first) = code.next(handle) else { return false };
    let Some(c1) = code.instruction(first).int_constant() else { return true };
    let Some(jump) = code.next(first) else { return false };
    let Some(second) = code.next(jump) else { return false };
    let Some(after) = code.next(second) else { return false };
    let Some(c2) = code.instruction(second).int_constant() else { return true };

    let jump_opcode = code.instruction(jump).opcode;
    let is_choice = test.target() == Some(second)
        && jump_opcode == op::GOTO
        && code.instruction(jump).target() == Some(after)
        && [first, jump, second, after].map(|h| code.targeter_count(h)) == [0, 0, 1, 1]
        && matches!((c1, c2), (1, 0) | (0, 1));
    if is_choice {
        let null_is_true = (test.opcode == op::IFNULL) == (c2 == 1);
        code.replace(handle, Instruction::simple(if null_is_true { NULL2Z } else { NONNULL2Z }));
        code.remove_targeters(second);
        code.remove_targeters(after);
        for nop in [first, jump, second] {
            code.replace(nop, Instruction::simple(op::NOP));
        }
    }
    true
}

/// `null == x` as `x == null`.
fn simplify_null_comparison(code: &mut MethodCode, handle: Handle) {
    let Some(load) = code.next(handle) else { return };
    let Some(test) = code.next(load) else { return };
    let is_load = matches!(code.instruction(load).opcode, op::ALOAD | op::ALOAD_0..=op::ALOAD_3);
    let opcode = match code.instruction(test).opcode {
        op::IF_ACMPNE => op::IFNONNULL,
        op::IF_ACMPEQ => op::IFNULL,
        _ => return,
    };
    if let (true, Some(target)) = (is_load, code.instruction(test).target()) {
        code.replace(handle, Instruction::simple(op::NOP));
        code.replace(test, Instruction::jump(opcode, target));
    }
}
