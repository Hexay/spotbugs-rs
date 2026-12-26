//! Port of `SuspiciousThreadInterrupted`: the static `Thread.interrupted()` called on an instance.

use std::collections::HashSet;

use super::context::ClassContext;
use crate::bugs::{BugReporter, LOW_PRIORITY, NORMAL_PRIORITY};
use crate::classfile::instructions::{op, Instruction, Instructions};
use crate::classfile::reader::Result;
use crate::classfile::{ConstantPool, MemberRef};

const THREAD: &str = "java/lang/Thread";

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Nothing,
    CurrentThread,
    PossibleThread,
    PoppedCurrentThread,
    PoppedPossibleThread,
}

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    for method in class.methods_with_code() {
        let mut current_thread_locals = HashSet::new();
        let mut state = State::Nothing;
        for instruction in Instructions::new(&method.code.bytecode) {
            let instruction = instruction?;
            let member = member(&instruction, &class.class.constants)?;
            state = match (state, instruction.opcode) {
                (State::PossibleThread, op::POP) => State::PoppedPossibleThread,
                (State::Nothing | State::PossibleThread, _) => {
                    loaded_thread(&instruction, member, &current_thread_locals)
                }
                (State::CurrentThread, op::POP) => State::PoppedCurrentThread,
                (State::CurrentThread, op::ASTORE | op::ASTORE_0..=op::ASTORE_3) => {
                    current_thread_locals.extend(instruction.register());
                    State::Nothing
                }
                (State::CurrentThread, _) => State::Nothing,
                (popped, opcode) => {
                    if opcode == op::INVOKESTATIC && is_thread_method(member, "interrupted", "()Z") {
                        let (kind, priority) = match popped {
                            State::PoppedCurrentThread => {
                                ("STI_INTERRUPTED_ON_CURRENTTHREAD", LOW_PRIORITY)
                            }
                            _ => ("STI_INTERRUPTED_ON_UNKNOWNTHREAD", NORMAL_PRIORITY),
                        };
                        bugs.report(method.bug_at(kind, priority, instruction.pc));
                    }
                    State::Nothing
                }
            };
        }
    }
    Ok(())
}

/// The state after an instruction that may push a thread.
fn loaded_thread(
    instruction: &Instruction,
    member: Option<MemberRef>,
    current_thread_locals: &HashSet<u16>,
) -> State {
    let is_thread = match instruction.opcode {
        op::INVOKESTATIC
            if is_thread_method(member, "currentThread", "()Ljava/lang/Thread;") =>
        {
            return State::CurrentThread;
        }
        op::ALOAD | op::ALOAD_0..=op::ALOAD_3 => {
            if instruction.register().is_some_and(|r| current_thread_locals.contains(&r)) {
                return State::CurrentThread;
            }
            true
        }
        op::GETFIELD | op::GETSTATIC => {
            member.is_some_and(|m| m.descriptor == "Ljava/lang/Thread;")
        }
        _ => member.is_some_and(|m| m.descriptor.ends_with("Ljava/lang/Thread;")),
    };
    if is_thread { State::PossibleThread } else { State::Nothing }
}

fn is_thread_method(member: Option<MemberRef>, name: &str, descriptor: &str) -> bool {
    member == Some(MemberRef { class: THREAD, name, descriptor })
}

/// The operand of a field read or method call.
fn member<'a>(
    instruction: &Instruction,
    constants: &'a ConstantPool,
) -> Result<Option<MemberRef<'a>>> {
    match instruction.opcode {
        op::GETFIELD | op::GETSTATIC | op::INVOKEVIRTUAL..=op::INVOKEINTERFACE => {
            constants.member(instruction.index()).map(Some)
        }
        _ => Ok(None),
    }
}
