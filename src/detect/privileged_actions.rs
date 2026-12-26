//! Port of `DoInsideDoPrivileged`.

use super::context::{is_main_method, ClassContext, ACC_PRIVATE};
use super::method_context::MethodContext;
use crate::bugs::{
    BugAccumulator, BugAnnotation, BugInstance, BugReporter, LOW_PRIORITY, NORMAL_PRIORITY,
};
use crate::classfile::instructions::{op, Instruction, Instructions};
use crate::classfile::reader::Result;

const JAVA_17: u16 = 61;

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    if class.class.major >= JAVA_17 {
        return Ok(());
    }
    let is_a = |supertype| class.shared.classes.is_subtype(&class.class.name, supertype);
    let is_action =
        is_a("java/security/PrivilegedAction") || is_a("java/security/PrivilegedExceptionAction");
    for method in class.methods_with_code() {
        let name = method.method.name.as_str();
        if is_action && name == "run"
            || method.method.access & ACC_PRIVATE != 0
            || name.starts_with("test")
        {
            continue;
        }
        let mut found = BugAccumulator::default();
        for instruction in Instructions::new(&method.code.bytecode) {
            let instruction = instruction?;
            if let Some(bug) = check(&method, &instruction)? {
                found.add(bug, method.accumulated_line_at(instruction.pc), bugs);
            }
        }
        found.report(bugs);
    }
    Ok(())
}

fn check(method: &MethodContext, instruction: &Instruction) -> Result<Option<BugInstance>> {
    let class = method.class;
    let constants = &class.class.constants;
    let (kind, priority, subject) = match instruction.opcode {
        op::INVOKEVIRTUAL => {
            let called = constants.member(instruction.index())?;
            if called.name != "setAccessible"
                || !matches!(called.class, "java/lang/reflect/Field" | "java/lang/reflect/Method")
            {
                return Ok(None);
            }
            let called = BugAnnotation::Method(class.called_method(called, false));
            ("DP_DO_INSIDE_DO_PRIVILEGED", LOW_PRIORITY, called)
        }
        op::NEW => {
            let created = constants.class_name(instruction.index())?;
            if !class.shared.classes.is_subtype(created, "java/lang/ClassLoader")
                || is_main_method(method.method)
            {
                return Ok(None);
            }
            let created = BugAnnotation::Class(class.foreign_class(created));
            ("DP_CREATE_CLASSLOADER_INSIDE_DO_PRIVILEGED", NORMAL_PRIORITY, created)
        }
        _ => return Ok(None),
    };
    let mut bug = method.bug(kind, priority);
    bug.annotations.push(subject);
    Ok(Some(bug))
}
