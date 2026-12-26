//! Calls of `Object.wait` and `Object.notify`, as `Hierarchy` recognizes them.

use crate::cfg::Instruction;
use crate::classfile::instructions::op;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MonitorCall {
    Wait,
    Notify,
}

impl MonitorCall {
    /// `isMonitorWait` and `isMonitorNotify`, which do not look at the class.
    pub fn of(instruction: &Instruction) -> Option<Self> {
        if !instruction.is_call() || instruction.opcode == op::INVOKESTATIC {
            return None;
        }
        let called = instruction.reference()?;
        match (called.name, called.descriptor) {
            ("wait", "()V" | "(J)V" | "(JI)V") => Some(Self::Wait),
            ("notify" | "notifyAll", "()V") => Some(Self::Notify),
            _ => None,
        }
    }
}
