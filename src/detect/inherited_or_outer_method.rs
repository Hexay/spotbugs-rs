//! Port of `ConfusionBetweenInheritedAndOuterMethod`: an inner class calls an inherited method
//! although an outer class declares the same one.

use std::rc::Rc;

use super::context::{is_synthetic, ClassContext};
use super::method_context::MethodContext;
use crate::analysis::MemberId;
use crate::bugs::{BugAccumulator, BugInstance, BugReporter, MethodAnnotation, HIGH_PRIORITY};
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::classfile::MemberRef;
use crate::stack::{argument_count, At};

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    if !class.class.name.contains('$')
        || !class.class.fields.iter().any(|field| field.name.starts_with("this$"))
    {
        return Ok(());
    }
    let mut found = BugAccumulator::default();
    for method in class.methods_with_code().filter(|method| !is_synthetic(method.method)) {
        // A call of `iterator()`, unless it turns out to belong to a loop over `this`.
        let mut pending: Option<BugInstance> = None;
        let mut scan = method.stack_scan();
        while let Some(at) = scan.next()? {
            let line = method.accumulated_line_at(at.instruction.pc);
            if let Some(bug) = pending.take().filter(|_| !stores_loop_iterator(&method, &at)) {
                found.add(bug, line.clone(), bugs);
            }
            if at.opcode() != op::INVOKEVIRTUAL {
                continue;
            }
            let called = class.class.constants.member(at.instruction.index())?;
            let receiver = scan.stack.item(argument_count(called.descriptor));
            if called.class != class.class.name || receiver.borrow().register != 0 {
                continue;
            }
            let Some(bug) = check_call(&method, called) else { continue };
            if called.name == "iterator"
                && called.descriptor == "()Ljava/util/Iterator;"
                && class.shared.classes.is_subtype(&class.class.name, "java/lang/Iterable")
            {
                pending = Some(bug);
            } else {
                found.add(bug, line, bugs);
            }
        }
    }
    found.report(bugs);
    Ok(())
}

/// The compiler's own variables have no name or one that ends with a dollar sign.
fn stores_loop_iterator(method: &MethodContext, at: &At) -> bool {
    let Some(register) = at.instruction.register().filter(|_| at.instruction.is_store()) else {
        return false;
    };
    let name = method.variable_name(register.into(), at.instruction.next_pc() as i32);
    method.code.local_variables().is_some() && name.map_or(true, |name| name.ends_with('$'))
}

/// `called` is a method of the visited class.
fn check_call(method: &MethodContext, called: MemberRef) -> Option<BugInstance> {
    let class = method.class;
    let invoked = resolve(class, called);
    if is_declared_in(&invoked, called.class) || is_synthetic_method(class, &invoked) {
        return None;
    }
    let mut outer = called.class;
    while let Some(end) = outer.rfind('$').filter(|end| *end > 0) {
        outer = &outer[..end];
        if class.class.superclass.as_deref() == Some(outer) {
            break;
        }
        let alternative = resolve(class, MemberRef { class: outer, ..called });
        if !is_declared_in(&alternative, outer) {
            continue;
        }
        let package = package_of(&invoked.class);
        let is_gui = package.starts_with("javax/swing") || package.starts_with("java/awt");
        let priority = HIGH_PRIORITY
            + i32::from(package == package_of(outer))
            + if is_gui { 2 } else { 0 }
            + i32::from(called.name == method.method.name);
        let kind = "IA_AMBIGUOUS_INVOCATION_OF_INHERITED_OR_OUTER_METHOD";
        let mut bug = method.bug(kind, priority);
        let inherited = class.known_method(&invoked, MethodAnnotation::INHERITED_ROLE);
        let role = MethodAnnotation::ALTERNATIVE_TARGET_ROLE;
        bug.annotations.extend([inherited, class.known_method(&alternative, role)]);
        return Some(bug);
    }
    None
}

fn resolve(class: &ClassContext, method: MemberRef) -> Rc<MemberId> {
    let shared = class.shared;
    shared.stack.members.method(&shared.classes, method, false)
}

fn is_declared_in(method: &MemberId, class: &str) -> bool {
    method.is_resolved && method.class == class
}

fn is_synthetic_method(class: &ClassContext, method: &MemberId) -> bool {
    let declaring = class.shared.classes.get(&method.class).ok().filter(|_| method.is_resolved);
    declaring.is_some_and(|c| method.find_in(&c.methods).is_some_and(is_synthetic))
}

fn package_of(class: &str) -> &str {
    class.rfind('/').map_or("", |end| &class[..end])
}
