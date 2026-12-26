//! Ports of `isNullComparison` and `normalizeNullComparison` in `DismantleBytecode`. The latest of
//! the previous opcodes comes first.

use crate::classfile::instructions::op;

pub fn compares_null(previous: &[u8]) -> bool {
    let is_load = |opcode: &u8| {
        matches!(*opcode, op::ALOAD | op::ALOAD_0..=op::ALOAD_3 | op::GETFIELD | op::GETSTATIC)
    };
    previous.iter().find(|opcode| !is_load(opcode)) == Some(&op::ACONST_NULL)
}

/// `ifnull` or `ifnonnull` for a comparison with a null loaded just before.
pub fn normalized_null_test(opcode: u8, previous: &[u8]) -> u8 {
    match opcode {
        op::IF_ACMPEQ if compares_null(previous) => op::IFNULL,
        op::IF_ACMPNE if compares_null(previous) => op::IFNONNULL,
        opcode => opcode,
    }
}
