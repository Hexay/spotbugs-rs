//! Port of `ReflectionIncreaseAccessibility`: public methods that create objects of, or write to
//! fields of, a class that the caller chooses.

use super::context::{ClassContext, ACC_PUBLIC};
use super::crashes::thrown_at_opcode;
use super::method_context::MethodContext;
use crate::bugs::{BugAccumulator, BugReporter, NORMAL_PRIORITY};
use crate::classfile::instructions::op;
use crate::classfile::reader::{ParseError, Result};
use crate::java::null_pointer_exception;
use crate::stack::{argument_count, Constant, Item, StackScan};

/// `found` outlives a class whose visit crashes.
pub fn visit(
    found: &mut BugAccumulator,
    class: &ClassContext,
    bugs: &mut BugReporter,
) -> Result<()> {
    if class.class.access & ACC_PUBLIC != 0 {
        for method in class.methods_with_code().filter(|m| m.method.access & ACC_PUBLIC != 0) {
            search(&method, found, bugs)?;
        }
    }
    std::mem::take(found).report(bugs);
    Ok(())
}

fn search(
    method: &MethodContext,
    found: &mut BugAccumulator,
    bugs: &mut BugReporter,
) -> Result<()> {
    let package = method.class.class_name.rsplit_once('.').map_or("", |(package, _)| package);
    let is_parameter = |item: &Item| item.is_initial_parameter && item.field().is_none();
    let classes = &method.class.shared.classes;
    let mut is_checked = false;
    let mut scan = StackScan::with_user_values(method.stack_subject());
    while let Some(at) = scan.next()? {
        if at.opcode() != op::INVOKEVIRTUAL {
            continue;
        }
        let called = method.member(&at.instruction)?;
        let receiver = scan.stack.item(argument_count(called.descriptor));
        let receiver = receiver.borrow();
        let name = receiver.signature.strip_prefix('L').and_then(|s| s.strip_suffix(';'));
        let Some(name) = name else { continue };
        if classes.problems.check(classes.java_class(name)).is_none() {
            continue;
        }
        classes.check(called.class);
        let is_known = || classes.find_invoked_method(called, false).is_some();
        if let Some(line) = line_using_method(name, is_checked, is_parameter(&receiver)) {
            if !is_known() {
                return Err(crash(line));
            }
        }
        let argument = scan.stack.item(0);
        let kind = match (name, called.name, called.descriptor) {
            ("java/lang/Class", "newInstance", "()Ljava/lang/Object;")
                if !is_checked && is_parameter(&receiver) =>
            {
                "REFLC_REFLECTION_MAY_INCREASE_ACCESSIBILITY_OF_CLASS"
            }
            (
                "java/lang/Class",
                "getDeclaredField",
                "(Ljava/lang/String;)Ljava/lang/reflect/Field;",
            ) => {
                if is_parameter(&argument.borrow()) {
                    scan.finish_instruction();
                    scan.stack.item(0).borrow_mut().user_value = Some(true);
                }
                continue;
            }
            ("java/lang/reflect/Field", name, _)
                if !is_checked && name.starts_with("set") && receiver.user_value == Some(true) =>
            {
                "REFLF_REFLECTION_MAY_INCREASE_ACCESSIBILITY_OF_FIELD"
            }
            ("java/lang/SecurityManager", "checkPackageAccess", "(Ljava/lang/String;)V") => {
                is_checked |= argument.borrow().constant == Some(Constant::string(package));
                continue;
            }
            _ => continue,
        };
        let line = method.accumulated_line_at(at.instruction.pc);
        found.add(method.bug(kind, NORMAL_PRIORITY), line, bugs);
    }
    Ok(())
}

/// Where the original first asks for the name of the called method. It does not expect that there
/// may be none, as for a method that is newer than the JDK.
fn line_using_method(receiver: &str, is_checked: bool, is_parameter: bool) -> Option<u32> {
    match receiver {
        "java/lang/Class" if !is_checked && is_parameter => Some(73),
        "java/lang/Class" => Some(79),
        "java/lang/reflect/Field" if !is_checked => Some(84),
        "java/lang/SecurityManager" => Some(92),
        _ => None,
    }
}

fn crash(line: u32) -> ParseError {
    const REASON: &str =
        "Cannot invoke \"edu.umd.cs.findbugs.ba.XMethod.getName()\" because \"met\" is null";
    let e = null_pointer_exception(REASON, &[]);
    let methods = [("sawOpcode", line)];
    ParseError::Thrown(Box::new(thrown_at_opcode(
        e,
        "ReflectionIncreaseAccessibility",
        &methods,
        None,
    )))
}
