//! Port of `FindArgumentAssertions`: public methods that check their arguments with `assert`.

use super::context::{ClassContext, ACC_PUBLIC, ACC_STATIC};
use super::method_context::MethodContext;
use crate::bugs::{BugReporter, LOW_PRIORITY};
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::stack::{argument_count, At, OpcodeStack};

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    if class.class.access & ACC_PUBLIC == 0 {
        return Ok(());
    }
    for method in class.methods_with_code().filter(|m| m.method.access & ACC_PUBLIC != 0) {
        let mut in_assert = false;
        let mut scan = method.stack_scan();
        while let Some(at) = scan.next()? {
            if in_assert && checks_argument(&method, &at, &scan.stack) {
                let pc = at.instruction.pc;
                bugs.report(method.bug_at("AA_ASSERTION_OF_ARGUMENTS", LOW_PRIORITY, pc));
            }
            let constants = &class.class.constants;
            let index = || at.instruction.index();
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

fn checks_argument(method: &MethodContext, at: &At, stack: &OpcodeStack) -> bool {
    let is_argument = |offset| stack.item(offset).borrow().is_initial_parameter;
    let operands = match at.opcode() {
        op::INSTANCEOF => {
            let is_static = method.method.access & ACC_STATIC != 0;
            return stack.depth() > 0
                && is_argument(0)
                && (is_static || stack.item(0).borrow().register != 0);
        }
        op::INVOKEVIRTUAL..=op::INVOKEINTERFACE => {
            let called = at.found_method().ok().flatten();
            called.map_or(0, |called| argument_count(&called.id.descriptor))
        }
        op::IFEQ..=op::IFLE | op::IFNULL | op::IFNONNULL => 1,
        op::LCMP..=op::DCMPG | op::IF_ICMPEQ..=op::IF_ACMPNE => 2,
        _ => 0,
    };
    (0..operands).any(is_argument)
}
