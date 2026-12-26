//! Port of `ConstructorThrow`: constructors that throw, which allows finalizer attacks.

mod known;
mod thrown;

use std::collections::HashSet;

use super::context::{ClassContext, ACC_FINAL};
use super::method_context::MethodContext;
use crate::bugs::{BugAccumulator, BugReporter, NORMAL_PRIORITY};
use crate::classfile::instructions::op;
use crate::classfile::reader::{Reader, Result};
use crate::classfile::{Attribute, ClassFile, MemberRef};
use crate::stack::OpcodeStack;
use thrown::{is_handled, qualified_name, ThrownExceptions};

const THROWABLE: &str = "java/lang/Throwable";

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    if can_only_have_safe_subclasses(class, class.class)? {
        return class.methods_with_code().try_for_each(|method| method.run_stack());
    }
    let classes = &class.shared.classes;
    let superclasses = classes.superclasses(class.class);
    let mut superclasses = classes.problems.check(superclasses).unwrap_or_default();
    superclasses.retain(|class| has_final_finalizer(class));
    if has_final_finalizer(class.class) || !superclasses.is_empty() {
        // The original visits the methods twice.
        class.methods_with_code().try_for_each(|method| method.run_stack())?;
        return class.methods_with_code().try_for_each(|method| method.run_stack());
    }

    let mut thrown = ThrownExceptions::default();
    for method in class.methods_with_code() {
        collect(&method, &mut thrown)?;
    }
    let mut found = BugAccumulator::default();
    for method in class.methods_with_code() {
        if method.method.name == "<init>" {
            visit_constructor(&method, &thrown, &mut found, bugs)?;
        } else {
            method.run_stack()?;
        }
    }
    found.report(bugs);
    Ok(())
}

fn can_only_have_safe_subclasses(context: &ClassContext, class: &ClassFile) -> Result<bool> {
    if class.access & ACC_FINAL != 0 {
        return Ok(true);
    }
    let mut permitted = None;
    for attribute in &class.attributes {
        if let Attribute::Other { name, data } = attribute {
            if name == "PermittedSubclasses" {
                permitted = Some(Reader::new(data).list(|r| class.constants.class_name(r.u16()?))?);
            }
        }
    }
    let Some(permitted) = permitted else { return Ok(false) };
    for name in permitted {
        let classes = &context.shared.classes;
        let Some(subclass) = classes.problems.check(classes.java_class(name)) else { return Ok(false) };
        if !can_only_have_safe_subclasses(context, &subclass)? {
            return Ok(false);
        }
    }
    Ok(true)
}

fn has_final_finalizer(class: &ClassFile) -> bool {
    class.methods.iter().any(|method| {
        method.name == "finalize" && method.descriptor == "()V" && method.access & ACC_FINAL != 0
    })
}

fn collect(method: &MethodContext, thrown: &mut ThrownExceptions) -> Result<()> {
    let class = method.class;
    let classes = &class.shared.classes;
    let caller = qualified_name(MemberRef {
        class: &class.class.name,
        name: &method.method.name,
        descriptor: &method.method.descriptor,
    });
    let mut scan = method.stack_scan();
    while let Some(at) = scan.next()? {
        let pc = at.instruction.pc;
        if at.opcode() == op::ATHROW {
            thrown.add_all(&caller, uncaught_exception(method, pc, &scan.stack)?);
            continue;
        }
        if !is_method_call(at.opcode()) {
            continue;
        }
        let called = method.member(&at.instruction)?;
        let called_name = qualified_name(called);
        if called.name == "<init>" || called_name == caller {
            continue;
        }
        thrown.add_call(&caller, &called_name, surrounding_handlers(method, pc)?);
        if let Ok(Some(declaration)) = at.found_method() {
            let declared = declaration.member().exceptions().iter();
            let is_known =
                |name: &&String| classes.problems.check(classes.java_class(name)).is_some();
            thrown.add_all(&called_name, declared.filter(is_known).cloned());
        }
    }
    Ok(())
}

fn visit_constructor(
    method: &MethodContext,
    thrown: &ThrownExceptions,
    found: &mut BugAccumulator,
    bugs: &mut BugReporter,
) -> Result<()> {
    let class = method.class;
    let classes = &class.shared.classes;
    let mut called_super = false;
    let mut scan = method.stack_scan();
    while let Some(at) = scan.next()? {
        let pc = at.instruction.pc;
        let throws = if at.opcode() == op::ATHROW {
            uncaught_exception(method, pc, &scan.stack)?.is_some()
        } else if is_method_call(at.opcode()) {
            let called = method.member(&at.instruction)?;
            called_super |= called.name == "<init>"
                && classes.is_known_subtype(&class.class.name, called.class) == Ok(true);
            let name = qualified_name(called);
            let uncaught = thrown.unhandled(classes, &name, &mut HashSet::new());
            let handlers = surrounding_handlers(method, pc)?;
            let is_uncaught =
                |name: &String| !handlers.iter().any(|h| is_handled(classes, name, h));
            called_super && uncaught.iter().any(is_uncaught)
        } else {
            false
        };
        if throws {
            let bug = method.bug_at("CT_CONSTRUCTOR_THROW", NORMAL_PRIORITY, pc);
            found.add(bug, method.accumulated_line_at(pc), bugs);
        }
    }
    Ok(())
}

fn is_method_call(opcode: u8) -> bool {
    matches!(opcode, op::INVOKEVIRTUAL..=op::INVOKEINTERFACE)
}

/// What `athrow` throws. `Throwable` does not count, as `finally` blocks throw it again.
fn uncaught_exception(
    method: &MethodContext,
    pc: usize,
    stack: &OpcodeStack,
) -> Result<Option<String>> {
    let classes = &method.class.shared.classes;
    let item = stack.item(0);
    let item = item.borrow();
    let name = item.signature.strip_prefix('L').and_then(|s| s.strip_suffix(';'));
    let is_known = |name: &str| classes.problems.check(classes.java_class(name)).is_some();
    let Some(name) = name.filter(|name| *name != THROWABLE && is_known(name)) else {
        return Ok(None);
    };
    let handlers = surrounding_handlers(method, pc)?;
    let is_caught = handlers.iter().any(|handler| is_handled(classes, name, handler));
    Ok((!is_caught).then(|| name.to_owned()))
}

/// The classes that the smallest `try` blocks around an instruction catch.
fn surrounding_handlers<'a>(method: &MethodContext<'a>, pc: usize) -> Result<Vec<&'a str>> {
    let mut size = usize::from(u16::MAX) + 1;
    let mut types = Vec::new();
    for handler in &method.code.handlers {
        let (start, end) = (usize::from(handler.start_pc), usize::from(handler.end_pc));
        if !(start..=end).contains(&pc) || end - start > size {
            continue;
        }
        if end - start < size {
            types.clear();
            size = end - start;
        }
        types.push(handler.catch_type);
    }
    let constants = &method.class.class.constants;
    types.into_iter().filter(|index| *index != 0).map(|index| constants.class_name(index)).collect()
}
