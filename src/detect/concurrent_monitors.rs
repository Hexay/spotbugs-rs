//! Port of `FindJSR166LockMonitorenter`: monitors of objects from `java.util.concurrent`.

use super::context::{ClassContext, ACC_PUBLIC};
use super::method_context::MethodContext;
use super::monitor_calls::MonitorCall;
use crate::bugs::{
    BugAnnotation, BugInstance, BugReporter, MethodAnnotation, TypeAnnotation, HIGH_PRIORITY,
    NORMAL_PRIORITY,
};
use crate::cfg::{Instruction, Location};
use crate::classfile::instructions::op;
use crate::classfile::{reader, MemberRef};
use crate::dataflow::{MethodAnalyses, Result};
use crate::types::Type;

const PACKAGE: &str = "java/util/concurrent";

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> reader::Result<()> {
    if class.class_name.starts_with("java.util.concurrent.") {
        return Ok(());
    }
    for method in class.methods_with_code() {
        // TODO: log the errors.
        let Ok(analyses) = method.analyses() else { continue };
        for at in analyses.cfg.locations() {
            let instruction = analyses.cfg.code.instruction(at.handle);
            let is_enter = instruction.opcode == op::MONITORENTER;
            if !is_enter && !is_monitor_call(instruction) {
                continue;
            }
            let Ok(Some(kind)) = type_of_instance(&analyses, at, instruction) else { continue };
            let bug = match is_enter {
                true => entered_monitor(&method, &analyses, at, &kind)?,
                false => monitor_call(&method, instruction, &kind),
            };
            if let Some(mut bug) = bug {
                let line = method.source_line_of(&analyses.cfg, at);
                bug.annotations.push(BugAnnotation::SourceLine(line));
                bugs.report(bug);
            }
        }
    }
    Ok(())
}

fn is_monitor_call(instruction: &Instruction) -> bool {
    instruction.opcode == op::INVOKEVIRTUAL && MonitorCall::of(instruction).is_some()
}

fn type_of_instance(
    analyses: &MethodAnalyses,
    at: Location,
    instruction: &Instruction,
) -> Result<Option<Type>> {
    let frame = analyses.types()?.at(at)?;
    if !frame.is_valid() {
        return Ok(None);
    }
    let kind = &frame.stack_value(instruction.consumed() - 1)?.kind;
    Ok(kind.is_reference().then(|| kind.clone()))
}

fn entered_monitor(
    method: &MethodContext,
    analyses: &MethodAnalyses,
    at: Location,
    kind: &Type,
) -> reader::Result<Option<BugInstance>> {
    let class = method.class;
    let lock = Type::of_class("java.util.concurrent.locks.Lock");
    let is_lock = class.shared.classes.is_subtype_of(kind, &lock).unwrap_or(false);
    let descriptor = kind.descriptor();
    let is_concurrent = descriptor.starts_with("Ljava/util/concurrent/");
    let (pattern, is_high) = if is_lock {
        ("JLM_JSR166_LOCK_MONITORENTER", is_concurrent)
    } else if is_concurrent {
        let is_list = descriptor == "Ljava/util/concurrent/CopyOnWriteArrayList;";
        ("JLM_JSR166_UTILCONCURRENT_MONITORENTER", is_list)
    } else {
        return Ok(None);
    };
    let mut bug = method.plain_bug(pattern, if is_high { HIGH_PRIORITY } else { NORMAL_PRIORITY });
    bug.annotations.push(class.type_annotation(&descriptor));
    bug.annotations.extend(method.top_value_source(analyses, at)?);
    Ok(Some(bug))
}

fn monitor_call(
    method: &MethodContext,
    instruction: &Instruction,
    kind: &Type,
) -> Option<BugInstance> {
    let class = method.class;
    let called = instruction.reference()?;
    let name = kind.class_name()?.replace('.', "/");
    if name == class.class.name || !name.starts_with(PACKAGE) {
        return None;
    }
    let classes = &class.shared.classes;
    let object_class = classes.problems.check(classes.get(&name))?;
    let (priority, alternatives) = match called.name {
        "wait" => (HIGH_PRIORITY, &["await"][..]),
        "notify" => (NORMAL_PRIORITY, &["signal", "countDown"][..]),
        _ => (NORMAL_PRIORITY, &["signalAll", "countDown"][..]),
    };
    let better = alternatives.iter().find_map(|alternative| {
        let wanted = MemberRef { class: &name, name: alternative, descriptor: "()V" };
        classes.find_declared_method(wanted, false)
    })?;
    if better.member().access & object_class.access & ACC_PUBLIC == 0 {
        return None;
    }
    let mut bug = method.plain_bug("JML_JSR166_CALLING_WAIT_RATHER_THAN_AWAIT", priority);
    bug.annotations.extend([
        BugAnnotation::Method(class.called_method(called, false)),
        class.known_method(&better.id, MethodAnnotation::ALTERNATIVE_TARGET_ROLE),
        class.described_type(&Type::of_class(&name), TypeAnnotation::FOUND_ROLE),
    ]);
    Some(bug)
}
