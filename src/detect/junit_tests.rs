//! Port of `InvalidJUnitTest`, which knows JUnit 3 only.

use super::context::{
    ClassContext, ACC_ABSTRACT, ACC_PRIVATE, ACC_PUBLIC, ACC_STATIC,
};
use super::method_context::MethodContext;
use crate::analysis::MissingClass;
use crate::bugs::{
    BugAnnotation, BugInstance, BugReporter, MethodAnnotation, LOW_PRIORITY, NORMAL_PRIORITY,
};
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::classfile::{ClassFile, Member, MemberRef};

const TEST_CASE: &str = "junit/framework/TestCase";
const OBJECT: &str = "java/lang/Object";

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    match is_test_case(class, class.class) {
        Ok(true) => {}
        Ok(false) => return Ok(()),
        Err(_) => {
            // The original blames the direct superclass, whichever ancestor is missing.
            if let Some(superclass) = &class.class.superclass {
                bugs.report_missing_class(superclass);
            }
            return Ok(());
        }
    }
    if class.class.access & ACC_ABSTRACT == 0 && !has_tests(class, class.class) {
        let mut bug = BugInstance::new("IJU_NO_TESTS", LOW_PRIORITY);
        bug.annotations.push(BugAnnotation::Class(class.annotation()));
        bugs.report(bug);
    }
    for method in class.class.methods.iter().filter(|m| m.name == "suite") {
        if let Some(kind) = wrong_suite(method) {
            let mut bug = BugInstance::new(kind, NORMAL_PRIORITY);
            class.add_class_and_method(method, &mut bug);
            bugs.report(bug);
        }
    }
    if class.class.superclass.as_deref() == Some(TEST_CASE) {
        return Ok(());
    }
    for method in class.methods_with_code() {
        let member = method.method;
        let (kind, pc) = match &*member.name {
            "setUp" => ("IJU_SETUP_NO_SUPER", 0),
            "tearDown" => ("IJU_TEARDOWN_NO_SUPER", method.code.bytecode.len() - 1),
            _ => continue,
        };
        if member.access & ACC_PRIVATE != 0
            || member.descriptor != "()V"
            || calls_overridden(&method)?
        {
            continue;
        }
        if let Some(overridden) = overridden_method(class, &member.name, bugs) {
            let mut bug = method.bug(kind, NORMAL_PRIORITY);
            bug.annotations.push(BugAnnotation::Method(overridden));
            method.add_line(pc, &mut bug);
            bugs.report(bug);
        }
    }
    Ok(())
}

/// `isJunit3TestCase`
pub fn is_test_case(
    context: &ClassContext,
    class: &ClassFile,
) -> std::result::Result<bool, MissingClass> {
    match class.superclass.as_deref() {
        Some(TEST_CASE) => Ok(true),
        None | Some(OBJECT) => Ok(false),
        Some(name) => is_test_case(context, &*context.shared.classes.get(name)?),
    }
}

fn has_tests(context: &ClassContext, class: &ClassFile) -> bool {
    let is_test = |m: &Member| {
        m.access & ACC_PUBLIC != 0 && m.name.starts_with("test") && m.descriptor == "()V"
            || m.name.starts_with("runTest") && m.descriptor.ends_with("()V")
            || is_suite(m)
    };
    let classes = &context.shared.classes;
    let parent = || classes.problems.check(classes.superclass(class)).flatten();
    class.methods.iter().any(is_test) || parent().is_some_and(|parent| has_tests(context, &parent))
}

fn is_suite(method: &Member) -> bool {
    method.name == "suite"
        && method.access & ACC_PUBLIC != 0
        && method.access & ACC_STATIC != 0
        && method.descriptor == "()Ljunit/framework/Test;"
}

fn wrong_suite(method: &Member) -> Option<&'static str> {
    if method.access & ACC_STATIC == 0 {
        return Some("IJU_SUITE_NOT_STATIC");
    }
    let is_right = method.access & ACC_PUBLIC != 0
        && matches!(
            &*method.descriptor,
            "()Ljunit/framework/Test;" | "()Ljunit/framework/TestSuite;"
        );
    (method.descriptor.starts_with("()") && !is_right).then_some("IJU_BAD_SUITE_METHOD")
}

/// Whether a method without arguments calls the one it overrides.
fn calls_overridden(method: &MethodContext) -> Result<bool> {
    let mut previous = op::NOP;
    let mut is_after_this = false;
    for instruction in method.instructions() {
        let instruction = instruction?;
        // Only every other of several `aload_0` in a row counts.
        is_after_this = previous == op::ALOAD_0 && !is_after_this;
        if is_after_this && instruction.opcode == op::INVOKESPECIAL {
            let called = method.member(&instruction)?;
            if called.name == method.method.name && called.descriptor == "()V" {
                return Ok(true);
            }
        }
        previous = instruction.opcode;
    }
    Ok(false)
}

/// The implementation in the nearest superclass, if it does something.
fn overridden_method(
    class: &ClassContext,
    name: &str,
    bugs: &BugReporter,
) -> Option<MethodAnnotation> {
    const TRIVIAL_LENGTH: usize = 3;
    let declared = |class: &ClassFile| {
        let is_implementation = |m: &&Member| {
            m.name == name && m.descriptor == "()V" && m.access & (ACC_PRIVATE | ACC_STATIC) == 0
        };
        class.methods.iter().find(is_implementation).cloned()
    };
    let classes = &class.shared.classes;
    let mut next = bugs.check_class(classes.superclass(class.class))?;
    while let Some(parent) = next {
        if let Some(method) = declared(&parent).filter(|m| m.access & ACC_ABSTRACT == 0) {
            let is_trivial = method.code().map_or(true, |c| c.bytecode.len() <= TRIVIAL_LENGTH);
            if parent.name == TEST_CASE || is_trivial {
                return None;
            }
            let member = MemberRef { class: &parent.name, name, descriptor: "()V" };
            let role = MethodAnnotation::OVERRIDDEN_ROLE;
            return Some(MethodAnnotation { role, ..class.called_method(member, false) });
        }
        next = bugs.check_class(classes.superclass(&parent))?;
    }
    None
}
