//! Port of `FindAssertionsWithSideEffects`.

use super::context::ClassContext;
use crate::bugs::{BugReporter, LOW_PRIORITY};
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::stack::At;

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    for method in class.methods_with_code() {
        let mut in_assert = false;
        let mut scan = method.stack_scan();
        while let Some(at) = scan.next()? {
            let index = || at.instruction.index();
            if in_assert {
                let kind = match at.opcode() {
                    op::INVOKEVIRTUAL..=op::INVOKEINTERFACE if calls_setter(class, &at)? => {
                        Some("ASE_ASSERTION_WITH_SIDE_EFFECT_METHOD")
                    }
                    op::IINC
                    | op::ISTORE
                    | op::ISTORE_0..=op::ISTORE_3
                    | op::PUTFIELD
                    | op::PUTSTATIC => Some("ASE_ASSERTION_WITH_SIDE_EFFECT"),
                    _ => None,
                };
                if let Some(kind) = kind {
                    bugs.report(method.bug_at(kind, LOW_PRIORITY, at.instruction.pc));
                }
            }
            let constants = &class.class.constants;
            match at.opcode() {
                op::GETSTATIC if constants.member(index())?.name == "$assertionsDisabled" => {
                    in_assert = true;
                }
                op::NEW if constants.class_name(index())? == "java/lang/AssertionError" => {
                    in_assert = false;
                }
                _ => {}
            }
        }
    }
    Ok(())
}

fn calls_setter(class: &ClassContext, at: &At) -> Result<bool> {
    let called = class.class.constants.member(at.instruction.index())?;
    let classes = &class.shared.classes;
    let Ok(owner) = classes.get(called.class) else { return Ok(false) };
    let is_static = at.opcode() == op::INVOKESTATIC;
    Ok(classes.find_invoked_method(called, is_static).is_some_and(|method| {
        class.looks_like_setter(&owner, &method) && class.is_mutable(called.class)
    }))
}
