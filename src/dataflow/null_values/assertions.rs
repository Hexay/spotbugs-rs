//! Port of `AssertionMethods`: instructions after which null does not matter, because they are part
//! of failing or of reporting an error.

use crate::cfg::{Handle, Instruction, MethodCode, Operand};
use crate::classfile::instructions::op;
use crate::classfile::{ClassFile, Constant, MemberRef};

// TODO: the system property `findbugs.assertionmethods`.
pub fn is_assertion(class: &ClassFile, code: &MethodCode, handle: Handle) -> bool {
    let instruction = code.instruction(handle);
    match (&instruction.operand, instruction.opcode) {
        (Operand::Member { member, .. }, op::GETSTATIC) => {
            is_severe_level(&member.class, &member.name)
        }
        (Operand::Member { index, .. } | Operand::Dynamic { index, .. }, _)
            if instruction.is_call() =>
        {
            // Calls to interfaces have another kind of constant, which the original overlooks.
            matches!(class.constants.get(*index), Ok(Constant::Methodref { .. }))
                && class.constants.member(*index).is_ok_and(is_assertion_method)
        }
        (Operand::Number(500), op::SIPUSH) => {
            code.next(handle).is_some_and(|next| sets_status(code.instruction(next)))
        }
        _ => false,
    }
}

/// `class` is slashed.
pub fn is_severe_level(class: &str, field: &str) -> bool {
    matches!(
        (class, field),
        ("java/util/logging/Level", "SEVERE") | ("org/apache/log4j/Level", "ERROR" | "FATAL")
    )
}

fn sets_status(instruction: &Instruction) -> bool {
    let called = instruction.member().filter(|_| instruction.opcode == op::INVOKEINTERFACE);
    called.is_some_and(|called| {
        let class = called.class.as_str();
        called.name == "setStatus"
            && matches!(
                class,
                "javax/servlet/http/HttpServletResponse" | "jakarta/servlet/http/HttpServletResponse"
            )
    })
}

fn is_assertion_method(method: MemberRef) -> bool {
    let MemberRef { class, name, descriptor } = method;
    let lower = name.to_lowercase();
    let starts = |prefixes: &[&str], name: &str| prefixes.iter().any(|p| name.starts_with(p));
    let parts = ["assert", "legal", "error", "abort", "failed"];
    let is_known_name = starts(&["throw", "fail", "fatal"], &lower)
        || starts(&["affirm", "panic", "logAndThrow"], name)
        || name == "logTerminal"
        || matches!(lower.as_str(), "insist" | "usage" | "exit")
        || parts.iter().any(|part| lower.contains(part));
    class.ends_with("Assert") && name.starts_with("is")
        || (descriptor.ends_with(")V") || descriptor.ends_with(")Z"))
            && (class.to_lowercase().contains("assert") || is_known_name)
        || name == "addOrThrowException"
}
