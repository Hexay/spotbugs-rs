//! Port of `FindNakedNotify`: a synchronized region that only calls `notify`.

use super::context::{ClassContext, ACC_SYNCHRONIZED, ACC_VOLATILE};
use crate::bugs::{BugReporter, NORMAL_PRIORITY};
use crate::classfile::instructions::{op, Instruction, Instructions};
use crate::classfile::reader::Result;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    Start,
    MonitorEntered,
    Loaded,
    NotifyCalled,
    LockLoaded,
    MonitorExited,
}

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    for method in class.methods_with_code() {
        let is_synchronized = method.method.access & ACC_SYNCHRONIZED != 0;
        let mut stage = if is_synchronized { Stage::MonitorEntered } else { Stage::Start };
        let mut updated_before = false;
        let mut notify_pc = 0;
        for instruction in Instructions::new(&method.code.bytecode) {
            let instruction = instruction?;
            let opcode = instruction.opcode;
            if stage == Stage::Start {
                updated_before |= may_update_state(class, &instruction)?;
            }
            let is_field_read = matches!(opcode, op::GETSTATIC | op::GETFIELD);
            stage = match stage {
                Stage::Start if opcode == op::MONITORENTER => Stage::MonitorEntered,
                Stage::MonitorEntered if instruction.is_load() || is_field_read => Stage::Loaded,
                Stage::Loaded
                    if instruction.is_load() || instruction.is_store() || is_field_read =>
                {
                    Stage::Loaded
                }
                Stage::Loaded if is_notify(class, &instruction)? => {
                    notify_pc = instruction.pc;
                    Stage::NotifyCalled
                }
                Stage::NotifyCalled => Stage::LockLoaded,
                Stage::LockLoaded if opcode == op::MONITOREXIT => {
                    if !updated_before {
                        bugs.report(method.bug_at("NN_NAKED_NOTIFY", NORMAL_PRIORITY, notify_pc));
                    }
                    updated_before = false;
                    Stage::MonitorExited
                }
                Stage::Loaded | Stage::LockLoaded => {
                    updated_before = false;
                    Stage::Start
                }
                unchanged => unchanged,
            };
        }
        if is_synchronized && stage == Stage::LockLoaded && !updated_before {
            bugs.report(method.bug_at("NN_NAKED_NOTIFY", NORMAL_PRIORITY, notify_pc));
        }
    }
    Ok(())
}

fn may_update_state(class: &ClassContext, instruction: &Instruction) -> Result<bool> {
    let constants = &class.class.constants;
    Ok(match instruction.opcode {
        op::PUTFIELD | op::PUTSTATIC => {
            let field = constants.member(instruction.index())?;
            let is_static = instruction.opcode == op::PUTSTATIC;
            let access = class.shared.classes.find_field(field, is_static).map(|found| found.access);
            access.is_some_and(|access| access & ACC_VOLATILE != 0)
        }
        op::INVOKEVIRTUAL..=op::INVOKEINTERFACE => {
            let name = constants.member(instruction.index())?.name;
            !matches!(name, "wait" | "notify" | "notifyAll")
        }
        _ => false,
    })
}

fn is_notify(class: &ClassContext, instruction: &Instruction) -> Result<bool> {
    if instruction.opcode != op::INVOKEVIRTUAL {
        return Ok(false);
    }
    let called = class.class.constants.member(instruction.index())?;
    Ok(matches!(called.name, "notify" | "notifyAll") && called.descriptor == "()V")
}
