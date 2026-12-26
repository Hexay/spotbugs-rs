//! Port of `ThrowingExceptions`: methods that throw exceptions of too general a type.

use super::context::{ClassContext, ACC_SYNTHETIC};
use super::method_context::MethodContext;
use crate::bugs::{BugAnnotation, BugReporter, LOW_PRIORITY};
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::classfile::{Attribute, ClassFile, Member};
use crate::stack::{argument_types, return_type, At};

const EXCEPTION: &str = "java/lang/Exception";
const THROWABLE: &str = "java/lang/Throwable";

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    for method in &class.class.methods {
        let mut declared = declared_exception(class, method);
        if let Some(code) = method.code() {
            let context = MethodContext { class, method, code };
            let mut scan = context.stack_scan();
            while let Some(at) = scan.next()? {
                if at.opcode() == op::ATHROW {
                    let thrown = scan.stack.item(0);
                    if *thrown.borrow().signature == *"Ljava/lang/RuntimeException;" {
                        report_runtime_exception(&context, at.instruction.pc, bugs);
                    }
                } else if declared.is_some_and(|exception| calls_thrower(&at, exception)) {
                    declared = None;
                }
            }
        }
        if let Some(exception) = declared {
            let kind = match exception {
                EXCEPTION => "THROWS_METHOD_THROWS_CLAUSE_BASIC_EXCEPTION",
                _ => "THROWS_METHOD_THROWS_CLAUSE_THROWABLE",
            };
            bugs.report(class.bug_in_method(kind, LOW_PRIORITY, method));
        }
    }
    Ok(())
}

fn report_runtime_exception(method: &MethodContext, pc: usize, bugs: &mut BugReporter) {
    let kind = "THROWS_METHOD_THROWS_RUNTIMEEXCEPTION";
    let mut bug = method.class.bug_in_method(kind, LOW_PRIORITY, method.method);
    bug.annotations.push(BugAnnotation::SourceLine(method.source_line_at(pc)));
    bugs.report(bug);
}

fn calls_thrower(at: &At, exception: &str) -> bool {
    matches!(at.opcode(), op::INVOKEVIRTUAL | op::INVOKEINTERFACE | op::INVOKESTATIC)
        && at.found_method().ok().flatten().is_some_and(|m| declares(m.member(), exception))
}

/// The first general exception that the method declares, unless a supertype forces it to.
fn declared_exception(class: &ClassContext, method: &Member) -> Option<&'static str> {
    if method.access & ACC_SYNTHETIC != 0 {
        return None;
    }
    let generic = generic_signature(method).map(generic_exceptions).filter(|e| !e.is_empty());
    let names = generic.unwrap_or_else(|| exceptions(method).collect());
    let general = names.into_iter().find_map(|name| match name.trim_start_matches('L') {
        EXCEPTION => Some(EXCEPTION),
        THROWABLE => Some(THROWABLE),
        _ => None,
    });
    general.filter(|exception| !parent_declares(class, class.class, method, exception))
}

/// Empty if there is no exception, not even a type variable.
fn generic_exceptions(signature: &str) -> Vec<&str> {
    let thrown = signature.split('^').skip(1);
    thrown.filter_map(|exception| Some(exception.split_once(';')?.0)).collect()
}

fn generic_signature(method: &Member) -> Option<&str> {
    method.attributes.iter().find_map(|attribute| match attribute {
        Attribute::Signature(signature) => Some(signature.as_str()),
        _ => None,
    })
}

fn exceptions(method: &Member) -> impl Iterator<Item = &str> {
    let names = method.attributes.iter().find_map(|attribute| match attribute {
        Attribute::Exceptions(names) => Some(names),
        _ => None,
    });
    names.into_iter().flatten().map(String::as_str)
}

fn declares(method: &Member, exception: &str) -> bool {
    exceptions(method).any(|name| name == exception)
}

/// Looks at the nearest overridden method on every path upwards.
fn parent_declares(
    class: &ClassContext,
    child: &ClassFile,
    method: &Member,
    exception: &str,
) -> bool {
    let classes = &class.shared.classes;
    let is_forced_by = |parent: &ClassFile| {
        let overridden = parent.methods.iter().find(|m| overrides(method, m));
        match overridden {
            Some(overridden) => declares(overridden, exception),
            None => parent_declares(class, parent, method, exception),
        }
    };
    let Some(superclass) = classes.problems.check(classes.superclass(child)) else { return false };
    let mut is_forced = superclass.is_some_and(|superclass| is_forced_by(&superclass));
    // Looks at all of them even if the answer is known, and at none if one is missing.
    for interface in classes.problems.check(classes.interfaces(child)).unwrap_or_default() {
        is_forced |= is_forced_by(&interface);
    }
    is_forced
}

fn overrides(child: &Member, parent: &Member) -> bool {
    if child.name != parent.name {
        return false;
    }
    let Some(signature) = generic_signature(parent) else {
        return child.descriptor == parent.descriptor;
    };
    let is_match = |generic: &str, plain: &str| {
        generic == plain || generic.starts_with('T') && plain.starts_with('L')
    };
    let signature = signature.find('(').map_or(signature, |start| &signature[start..]);
    let returned = return_type(signature).split('^').next().unwrap_or_default();
    let has_exceptions = signature.contains('^');
    let wanted = generic_arguments(signature);
    let arguments: Vec<&str> = argument_types(&child.descriptor).collect();
    wanted.len() == arguments.len()
        && wanted.iter().zip(&arguments).all(|(generic, plain)| is_match(generic, plain))
        && returns_match(returned, return_type(&child.descriptor), has_exceptions)
}

/// The original leaves thrown exceptions in the generic return type, which then only matches if it
/// is a type variable.
fn returns_match(generic: &str, plain: &str, has_exceptions: bool) -> bool {
    generic.starts_with('T') && plain.starts_with('L') || generic == plain && !has_exceptions
}

/// `GenericSignatureParser.getArguments`
fn generic_arguments(signature: &str) -> Vec<&str> {
    let mut rest = signature.strip_prefix('(').unwrap_or(signature);
    let mut arguments = Vec::new();
    while !rest.is_empty() && !rest.starts_with([')', '^']) {
        let start = rest.len() - rest.trim_start_matches(['[', '+', '-', '!']).len();
        let mut depth = 0;
        let is_end = |(_, c): &(usize, char)| {
            depth += i32::from(*c == '<') - i32::from(*c == '>');
            *c == ';' && depth == 0
        };
        let end = match rest[start..].starts_with(['L', 'T']) {
            true => rest[start..].char_indices().find(is_end).map_or(rest.len(), |(i, _)| start + i + 1),
            false => (start + 1).min(rest.len()),
        };
        let (argument, tail) = rest.split_at(end);
        arguments.push(argument);
        rest = tail;
    }
    arguments
}
