//! Port of `InfiniteRecursiveLoop`: methods that always call themselves again.

use super::context::{ClassContext, ACC_PRIVATE, ACC_STATIC};
use super::method_context::MethodContext;
use crate::bugs::{BugReporter, HIGH_PRIORITY, NORMAL_PRIORITY};
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::classfile::MemberRef;
use crate::stack::{argument_count, At, OpcodeStack};

/// What happened in a method before the current instruction.
struct Progress {
    has_branched: bool,
    has_returned: bool,
    has_changed_state: bool,
    largest_branch_target: i64,
}

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    for method in class.methods_with_code() {
        let mut progress = Progress {
            has_branched: false,
            has_returned: false,
            has_changed_state: false,
            largest_branch_target: -1,
        };
        let mut scan = method.stack_scan();
        while let Some(at) = scan.next_instruction()? {
            let is_done =
                progress.has_returned && progress.has_branched && progress.has_changed_state;
            if !is_done && !scan.stack.is_top() {
                if matches!(at.opcode(), op::INVOKEVIRTUAL..=op::INVOKEINTERFACE) {
                    let called = class.class.constants.member(at.instruction.index())?;
                    check_call(&method, &at, called, &scan.stack, &progress, bugs);
                    progress.has_changed_state |=
                        !matches!(called.name, "print" | "println" | "log" | "toString");
                }
                progress.note_effects(at.opcode());
            }
            progress.note_branches(&at);
        }
    }
    Ok(())
}

impl Progress {
    fn note_effects(&mut self, opcode: u8) {
        self.has_returned |= matches!(opcode, op::IRETURN..=op::RETURN);
        self.has_branched |= matches!(opcode, op::IRETURN..=op::RETURN | op::ATHROW);
        self.has_changed_state |=
            matches!(opcode, op::PUTSTATIC | op::PUTFIELD | op::IASTORE..=op::SASTORE);
    }

    fn note_branches(&mut self, at: &At) {
        let next = at.instruction.next_pc() as i64;
        for target in at.instruction.targets() {
            if target != next {
                self.largest_branch_target = self.largest_branch_target.max(target);
                self.has_branched = true;
            }
        }
    }
}

fn check_call(
    method: &MethodContext,
    at: &At,
    called: MemberRef,
    stack: &OpcodeStack,
    progress: &Progress,
    bugs: &mut BugReporter,
) {
    let pc = at.instruction.pc;
    if at.opcode() != op::INVOKESTATIC
        && at.opcode() != op::INVOKESPECIAL
        && (called.name, called.descriptor) == ("add", "(Ljava/lang/Object;)Z")
        && stack.depth() >= 2
    {
        let register = stack.item(0).borrow().register;
        if register > 0 && register == stack.item(1).borrow().register {
            bugs.report(method.bug_at("IL_CONTAINER_ADDED_TO_ITSELF", NORMAL_PRIORITY, pc));
        }
    }
    if calls_itself(method, at, called) && is_infinite(method, at, stack, progress) {
        bugs.report(method.bug_at("IL_INFINITE_RECURSIVE_LOOP", HIGH_PRIORITY, pc));
    }
}

fn calls_itself(method: &MethodContext, at: &At, called: MemberRef) -> bool {
    let caller = method.method;
    let is_static = caller.access & ACC_STATIC != 0;
    let is_special = caller.access & ACC_PRIVATE != 0 && !is_static || caller.name == "<init>";
    called.name == caller.name
        && called.descriptor == caller.descriptor
        && (at.opcode() == op::INVOKESTATIC) == is_static
        && (at.opcode() == op::INVOKESPECIAL) == is_special
        && (at.opcode() == op::INVOKEINTERFACE
            || at.called_method().is_ok_and(|called| called.class == method.class.class.name))
}

fn is_infinite(
    method: &MethodContext,
    at: &At,
    stack: &OpcodeStack,
    progress: &Progress,
) -> bool {
    let is_static = at.opcode() == op::INVOKESTATIC;
    let is_constructor = method.method.name == "<init>";
    let parameters = argument_count(&method.method.descriptor) + usize::from(!is_static);
    let is_own_parameter = |i: usize| {
        let item = stack.item(parameters - 1 - i);
        let item = item.borrow();
        item.is_initial_parameter && item.register == i as i32
    };
    let has_same_arguments = || (usize::from(is_constructor)..parameters).all(is_own_parameter);
    let is_this = || {
        let receiver = stack.item(parameters - 1);
        let own_type = format!("L{};", method.class.class.name);
        is_own_parameter(0) && *receiver.borrow().signature == *own_type
    };
    !progress.has_changed_state && has_same_arguments()
        || (is_static || is_constructor || is_this())
            && (!progress.has_branched
                || !progress.has_returned
                    && progress.largest_branch_target < at.instruction.pc as i64)
}
