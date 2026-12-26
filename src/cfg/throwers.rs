//! Port of `BetterCFGBuilder2.isPEI`: which instructions get exception edges.

use super::instruction::{Handle, Instruction, Operand};
use super::method_code::MethodCode;
use super::CfgError;
use crate::classfile::instructions::op;

pub(super) fn can_throw(code: &MethodCode, handle: Handle) -> Result<bool, CfgError> {
    let instruction = code.instruction(handle);
    Ok(match instruction.opcode {
        op::GETFIELD if !code.is_static => !is_safe_receiver(code, code.previous(handle)),
        op::PUTFIELD if !code.is_static => return can_put_throw(code, handle, instruction),
        op::IALOAD..=op::SALOAD
        | op::IASTORE..=op::SASTORE
        | op::IDIV
        | op::LDIV
        | op::IREM
        | op::LREM
        | op::GETFIELD
        | op::PUTFIELD
        | op::NEWARRAY
        | op::ANEWARRAY
        | op::ARRAYLENGTH
        | op::ATHROW
        | op::CHECKCAST
        | op::MONITORENTER
        | op::MULTIANEWARRAY => true,
        _ => instruction.is_call(),
    })
}

/// Looks backwards for the instruction that pushed the object.
fn can_put_throw(code: &MethodCode, handle: Handle, put: &Instruction) -> Result<bool, CfgError> {
    let mut depth = put.consumed();
    let mut current = code.previous(handle);
    while let Some(previous) = current {
        current = code.previous(previous);
        let instruction = code.instruction(previous);
        if instruction.is_goto() {
            if instruction.target() != Some(handle) {
                return Ok(true);
            }
            depth = put.consumed();
        } else if instruction.is_branch() && !instruction.is_if() {
            return Ok(true);
        }
        depth = match (instruction.opcode, depth) {
            (op::DUP_X2, 4) | (op::DUP_X1, 3) => 1,
            (op::DUP2, 2) => put.consumed(),
            _ => (depth + instruction.consumed()).saturating_sub(instruction.produced()),
        };
        if depth < 1 {
            return Err(CfgError(format!(
                "Invalid stack at {} when checking {}",
                code.describe(previous),
                code.describe(handle)
            )));
        }
        if depth == 1 {
            if current.is_some_and(|before| code.instruction(before).is_branch()) {
                continue;
            }
            return Ok(!is_safe_receiver(code, current));
        }
    }
    Ok(true)
}

/// Whether an instruction loads an object that is known not to be null: `this` or an outer `this`.
fn is_safe_receiver(code: &MethodCode, mut handle: Option<Handle>) -> bool {
    while let Some(current) = handle {
        let instruction = code.instruction(current);
        match (instruction.opcode, &instruction.operand) {
            (op::DUP, _) => handle = code.previous(current),
            (op::ALOAD_0, _) => return true,
            (op::GETFIELD, Operand::Member { member, .. }) => {
                return member.name.starts_with("this$");
            }
            _ => return false,
        }
    }
    false
}
