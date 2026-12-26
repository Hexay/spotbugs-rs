//! Ports of `FindNonSerializableStoreIntoSession`, `FindNonSerializableValuePassedToWriteObject`
//! and `FindUseOfNonSerializableValue`, which does the work of both others.

use super::context::ClassContext;
use super::deep_subtypes::DeepSubtypes;
use super::method_context::MethodContext;
use crate::bugs::{
    BugAccumulator, BugAnnotation, BugInstance, BugReporter, SourceLine, TypeAnnotation,
    HIGH_PRIORITY, LOW_PRIORITY, NORMAL_PRIORITY,
};
use crate::cfg::Instruction;
use crate::classfile::instructions::op;
use crate::classfile::reader;
use crate::dataflow::Result;
use crate::types::Type;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Use {
    StoredInSession,
    Written,
}

pub fn stored_in_session(class: &ClassContext, bugs: &mut BugReporter) -> reader::Result<()> {
    report_accumulated(class, bugs, |instruction| {
        let is_interface_call = instruction.opcode == op::INVOKEINTERFACE;
        use_by(instruction).filter(|used| is_interface_call && *used == Use::StoredInSession)
    })
}

pub fn any_use(class: &ClassContext, bugs: &mut BugReporter) -> reader::Result<()> {
    report_accumulated(class, bugs, use_by)
}

pub fn written(class: &ClassContext, bugs: &mut BugReporter) -> reader::Result<()> {
    let is_written = |instruction: &Instruction| use_by(instruction).filter(|u| *u == Use::Written);
    for method in class.methods_with_code() {
        let _ = find(&method, is_written, |mut bug, line| {
            bug.annotations.push(BugAnnotation::SourceLine(line));
            bugs.report(bug);
        });
    }
    Ok(())
}

fn report_accumulated(
    class: &ClassContext,
    bugs: &mut BugReporter,
    use_by: fn(&Instruction) -> Option<Use>,
) -> reader::Result<()> {
    for method in class.methods_with_code() {
        let mut found = BugAccumulator::default();
        let _ = find(&method, use_by, |bug, line| found.add(bug, line, bugs));
        found.report(bugs);
    }
    Ok(())
}

fn use_by(instruction: &Instruction) -> Option<Use> {
    let called = instruction.reference().filter(|_| instruction.is_call())?;
    match (called.name, called.class) {
        ("setAttribute", "javax/servlet/http/HttpSession" | "jakarta/servlet/http/HttpSession") => {
            Some(Use::StoredInSession)
        }
        ("writeObject", "java/io/ObjectOutput" | "java/io/ObjectOutputStream") => {
            Some(Use::Written)
        }
        _ => None,
    }
}

fn find(
    method: &MethodContext,
    use_by: impl Fn(&Instruction) -> Option<Use>,
    mut report: impl FnMut(BugInstance, SourceLine),
) -> Result<()> {
    if method.has_opcode(&[op::INSTANCEOF, op::CHECKCAST]) {
        return Ok(());
    }
    let analyses = method.analyses()?;
    let cfg = &analyses.cfg;
    let types = analyses.types()?;
    let deep = DeepSubtypes::new(method.class.shared);
    for at in cfg.locations() {
        let Some(used) = use_by(cfg.code.instruction(at.handle)) else { continue };
        let frame = types.at(at)?;
        if !frame.is_valid() {
            continue;
        }
        let kind = &frame.peek()?.kind;
        if !kind.is_reference() || matches!(kind, Type::Null) {
            continue;
        }
        let Ok(mut likelihood) = deep.is_serializable(kind) else { continue };
        if likelihood >= 0.9 {
            continue;
        }
        let Ok(problem) = deep.least_serializable_component(kind) else { continue };
        if used == Use::Written {
            let is_remote = deep.is_remote(kind);
            if is_remote >= 0.9 {
                continue;
            }
            likelihood = likelihood.max(is_remote);
        }
        let pattern = match used {
            Use::StoredInSession => "J2EE_STORE_OF_NON_SERIALIZABLE_OBJECT_INTO_SESSION",
            Use::Written => "DMI_NONSERIALIZABLE_OBJECT_WRITTEN",
        };
        let priority = match likelihood {
            _ if likelihood < 0.15 => HIGH_PRIORITY,
            _ if likelihood > 0.5 => LOW_PRIORITY,
            _ => NORMAL_PRIORITY,
        };
        let mut bug = method.method_gen_bug(pattern, priority, cfg);
        let problem = method.class.described_type(&problem, TypeAnnotation::FOUND_ROLE);
        bug.annotations.push(problem);
        report(bug, method.source_line_of(cfg, at));
    }
    Ok(())
}
