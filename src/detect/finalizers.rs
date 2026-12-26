//! Port of `FindFinalizeInvocations`: useless, wrong or explicitly called finalizers.

use super::context::{
    ClassContext, ACC_ABSTRACT, ACC_FINAL, ACC_PRIVATE, ACC_PUBLIC, ACC_STATIC,
};
use super::method_context::MethodContext;
use crate::bugs::{
    BugAccumulator, BugAnnotation, BugInstance, BugReporter, HIGH_PRIORITY, NORMAL_PRIORITY,
};
use crate::classfile::instructions::{op, Instructions};
use crate::classfile::reader::Result;
use crate::classfile::Member;

const OBJECT: &str = "java/lang/Object";

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    let public = |m: &&Member| is_finalizer(m) && m.access & ACC_PUBLIC != 0;
    for method in class.class.methods.iter().filter(public) {
        let mut bug = BugInstance::new("FI_PUBLIC_SHOULD_BE_PROTECTED", NORMAL_PRIORITY);
        class.add_class_and_method(method, &mut bug);
        bugs.report(bug);
    }
    for method in class.methods_with_code() {
        let calls_super = report_calls(&method, bugs)?;
        if is_finalizer(method.method) {
            check_finalizer(&method, calls_super, bugs);
        }
    }
    Ok(())
}

/// Reports explicit calls and returns whether the method calls `super.finalize`.
fn report_calls(method: &MethodContext, bugs: &mut BugReporter) -> Result<bool> {
    let class = method.class;
    let mut found = BugAccumulator::default();
    let mut calls_super = false;
    for instruction in Instructions::new(&method.code.bytecode) {
        let instruction = instruction?;
        if !matches!(instruction.opcode, op::INVOKEVIRTUAL | op::INVOKESPECIAL) {
            continue;
        }
        let called = class.class.constants.member(instruction.index())?;
        if called.name != "finalize" {
            continue;
        }
        if instruction.opcode == op::INVOKESPECIAL {
            calls_super = true;
        } else if called.descriptor == "()V" {
            let in_finalizer = is_finalizer(method.method);
            let priority = if in_finalizer { HIGH_PRIORITY } else { NORMAL_PRIORITY };
            let mut bug = method.bug("FI_EXPLICIT_INVOCATION", priority);
            let called = class.called_method(called, false);
            bug.annotations.push(BugAnnotation::Method(called));
            found.add(bug, method.accumulated_line_at(instruction.pc), bugs);
        }
    }
    found.report(bugs);
    Ok(calls_super)
}

fn check_finalizer(method: &MethodContext, calls_super: bool, bugs: &mut BugReporter) {
    let inherited = inherited_finalizer(method.class, bugs);
    let super_has_none = inherited == OBJECT;
    let kind = match method.code.bytecode.len() {
        1 if super_has_none && method.method.access & ACC_FINAL != 0 => return,
        1 if super_has_none => "FI_EMPTY",
        1 => "FI_NULLIFY_SUPER",
        5 if calls_super => "FI_USELESS",
        _ if !calls_super && !super_has_none => "FI_MISSING_SUPER_CALL",
        _ => return,
    };
    let mut bug = method.bug(kind, NORMAL_PRIORITY);
    if matches!(kind, "FI_NULLIFY_SUPER" | "FI_MISSING_SUPER_CALL") {
        let inherited = method.class.foreign_class(&inherited);
        bug.annotations.push(BugAnnotation::Class(inherited));
    }
    bugs.report(bug);
}

/// The superclass with the overridden finalizer. As in the original, this is the class itself
/// when a superclass is missing.
fn inherited_finalizer(class: &ClassContext, bugs: &BugReporter) -> String {
    let superclasses = class.shared.classes.superclasses(class.class);
    let superclasses = bugs.check_class(superclasses).unwrap_or_default();
    let hidden = ACC_PRIVATE | ACC_STATIC;
    let implements = |m: &&Member| m.name == "finalize" && m.descriptor == "()V" && m.access & hidden == 0;
    // Only the first match in a class counts, abstract or not.
    let found = superclasses.iter().find(|c| {
        c.methods.iter().find(implements).is_some_and(|m| m.access & ACC_ABSTRACT == 0)
    });
    found.map_or_else(|| class.class.name.clone(), |c| c.name.clone())
}

fn is_finalizer(method: &Member) -> bool {
    method.name == "finalize" && method.descriptor == "()V"
}
