//! Where null is checked: ports of `BasicBlock.isNullCheck` and
//! `UnconditionalValueDerefAnalysis.isNullCheck`.

use super::graph::{BlockId, Cfg};
use super::instruction::{Handle, Operand};
use super::method_code::MethodCode;
use crate::classfile::instructions::op;

impl Cfg {
    /// Whether a block stands for the check that the JVM does before an instruction.
    pub fn is_null_check(&self, id: BlockId) -> bool {
        let block = self.block(id);
        let thrower = block.thrower.filter(|_| block.first().is_none());
        thrower.is_some_and(|thrower| {
            matches!(
                self.code.instruction(thrower).opcode,
                op::GETFIELD
                    | op::PUTFIELD
                    | op::INVOKESPECIAL
                    | op::INVOKEVIRTUAL
                    | op::INVOKEINTERFACE
                    | op::IALOAD..=op::SALOAD
                    | op::IASTORE..=op::SASTORE
                    | op::MONITORENTER
                    | op::ARRAYLENGTH
                    | op::ATHROW
            )
        })
    }
}

impl MethodCode {
    /// Whether a jump skips `throw new NullPointerException(...)`.
    pub fn is_explicit_null_check(&self, handle: Handle) -> bool {
        if self.instruction(handle).opcode != op::IFNONNULL {
            return false;
        }
        let mut rest = (handle + 1..self.handles().end).map(|handle| self.instruction(handle));
        let creates = rest.next().is_some_and(|new| {
            let is_exception = |name: &str| name == "java/lang/NullPointerException";
            matches!(&new.operand, Operand::Class { name, .. } if is_exception(name))
                && new.opcode == op::NEW
        });
        let mut rest = rest.map(|instruction| instruction.opcode);
        let mut next = || rest.next();
        creates
            && next() == Some(op::DUP)
            && match next() {
                Some(op::LDC | op::ALOAD | op::ALOAD_0..=op::ALOAD_3) => {
                    next() == Some(op::INVOKESPECIAL)
                }
                opcode => opcode == Some(op::INVOKESPECIAL),
            }
            && next() == Some(op::ATHROW)
    }
}
