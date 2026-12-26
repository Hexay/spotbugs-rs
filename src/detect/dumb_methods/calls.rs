//! Calls that are pointless or dangerous by themselves.

use super::{Found, Spot};
use crate::bugs::{ClassAnnotation,HIGH_PRIORITY, LOW_PRIORITY, NORMAL_PRIORITY};
use crate::classfile::descriptor::{argument_count, argument_types, arguments_size};
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::classfile::{Attribute, MemberRef};
use crate::detect::context::ACC_STATIC;
use crate::detect::method_context::MethodContext;
use crate::stack::Constant;
use crate::types::Type;

const SYSTEM: &str = "java/lang/System";
const RUNTIME: &str = "java/lang/Runtime";
const STRING: &str = "java/lang/String";
const THREAD: &str = "java/lang/Thread";

pub fn visit(spot: &Spot, is_main: bool, found: &mut Found) -> Result<()> {
    let Some(called) = spot.called else { return Ok(()) };
    if let Some((kind, priority)) = simple_kind(spot, called, is_main) {
        found.accumulate(spot, spot.bug(kind, priority));
    }
    if !is_main && spot.calls(op::INVOKESTATIC, SYSTEM, "exit") {
        find_exit(spot, found);
    }
    for (kind, priority) in kinds_with_called_method(spot, called) {
        let mut bug = spot.bug(kind, priority);
        bug.annotations.push(spot.called_method()?);
        found.accumulate(spot, bug);
    }
    find_invisible_annotation(spot, called, found)?;
    find_useless_thread(spot, called, found);
    if spot.at.opcode() == op::INVOKEVIRTUAL
        && called.name == "wait"
        && matches!(called.descriptor, "()V" | "(J)V" | "(JI)V")
        && waits_on_condition(spot, called)
    {
        found.accumulate(spot, spot.bug("DM_MONITOR_WAIT_ON_CONDITION", HIGH_PRIORITY));
    }
    Ok(())
}

/// The bugs that only name the method they are in.
fn simple_kind(spot: &Spot, called: MemberRef, is_main: bool) -> Option<(&'static str, i32)> {
    let class = spot.method.class;
    let returns_string = called.descriptor == "()Ljava/lang/String;";
    Some(match (spot.at.opcode(), called.class, called.name) {
        (
            op::INVOKEVIRTUAL,
            "java/util/concurrent/ScheduledThreadPoolExecutor",
            "setMaximumPoolSize",
        ) => (
            "DMI_FUTILE_ATTEMPT_TO_CHANGE_MAXPOOL_SIZE_OF_SCHEDULED_THREAD_POOL_EXECUTOR",
            HIGH_PRIORITY,
        ),
        (op::INVOKEVIRTUAL, "java/util/HashMap", "get")
        | (op::INVOKEINTERFACE, "java/util/Map", "get")
        | (op::INVOKEVIRTUAL, "java/util/HashSet", "contains")
        | (op::INVOKEINTERFACE, "java/util/Set", "contains")
            if &*spot.stack.item(0).borrow().signature == "Ljava/net/URL;" =>
        {
            ("DMI_COLLECTION_OF_URLS", HIGH_PRIORITY)
        }
        (op::INVOKEVIRTUAL, window, name)
            if is_main
                && window.starts_with("javax/swing/")
                && matches!(
                    (name, called.descriptor),
                    ("show" | "pack", "()V") | ("setVisible", "(Z)V")
                ) =>
        {
            ("SW_SWING_METHODS_INVOKED_IN_SWING_THREAD", LOW_PRIORITY)
        }
        (op::INVOKESPECIAL, STRING, "<init>") => match called.descriptor {
            "(Ljava/lang/String;)V" if !class.is_jsp() => ("DM_STRING_CTOR", NORMAL_PRIORITY),
            "()V" => ("DM_STRING_VOID_CTOR", NORMAL_PRIORITY),
            _ => return None,
        },
        (op::INVOKESTATIC, SYSTEM, "runFinalizersOnExit")
        | (op::INVOKEVIRTUAL, RUNTIME, "runFinalizersOnExit") => {
            ("DM_RUN_FINALIZERS_ON_EXIT", HIGH_PRIORITY)
        }
        (op::INVOKESPECIAL, "java/lang/Boolean", "<init>") if may_use_boolean_constants(spot) => {
            ("DM_BOOLEAN_CTOR", NORMAL_PRIORITY)
        }
        (op::INVOKEVIRTUAL, STRING, "toString") if returns_string => {
            ("DM_STRING_TOSTRING", LOW_PRIORITY)
        }
        (op::INVOKEVIRTUAL, STRING, "toUpperCase" | "toLowerCase") if returns_string => {
            ("DM_CONVERT_CASE", LOW_PRIORITY)
        }
        _ => return None,
    })
}

fn may_use_boolean_constants(spot: &Spot) -> bool {
    let class = spot.method.class.class;
    // The original overlooks the modifier for synthetic classes.
    let is_generated = class.superclass.as_deref() == Some("java/rmi/server/RemoteStub")
        || class.attributes.iter().any(|attribute| matches!(attribute, Attribute::Synthetic));
    class.major >= 48 && class.name != "java/lang/Boolean" && !is_generated
}

fn find_exit(spot: &Spot, found: &mut Found) {
    const EXPECTED: [&str; 7] = ["exit", "Exit", "crash", "Crash", "die", "Die", "main"];
    let method = spot.method.method;
    if method.name == "processWindowEvent"
        || method.name.starts_with("windowClos")
        || EXPECTED.iter().any(|part| method.name.contains(part))
    {
        return;
    }
    let is_static = method.access & ACC_STATIC != 0;
    let priority = if is_static { LOW_PRIORITY } else { NORMAL_PRIORITY };
    let line = spot.method.source_line_at(spot.pc());
    found.accumulated.add(spot.bug("DM_EXIT", priority), line, found.bugs);
}

/// The bugs that name the method they are in and the one it calls, once for each occurrence.
fn kinds_with_called_method(spot: &Spot, called: MemberRef) -> Vec<(&'static str, i32)> {
    let opcode = spot.at.opcode();
    let mut kinds = Vec::new();
    if opcode == op::INVOKESTATIC
        && called.class == "org/easymock/EasyMock"
        && (matches!(called.name, "replay" | "verify") || called.name.starts_with("reset"))
        && called.descriptor == "([Ljava/lang/Object;)V"
        && spot.at.previous[..2] == [op::ANEWARRAY, op::ICONST_0]
    {
        kinds.push(("DMI_VACUOUS_CALL_TO_EASYMOCK_METHOD", NORMAL_PRIORITY));
    }
    let count = argument_count(called.descriptor);
    for (index, parameter) in argument_types(called.descriptor).enumerate() {
        let is_thread = || {
            &*spot.stack.item(count - 1 - index).borrow().signature == "Ljava/lang/Thread;"
        };
        if parameter == "Ljava/lang/Runnable;" && is_thread() {
            kinds.push(("DMI_THREAD_PASSED_WHERE_RUNNABLE_EXPECTED", NORMAL_PRIORITY));
        }
    }
    if spot.previous == op::I2L
        && spot.calls(op::INVOKESTATIC, "java/lang/Double", "longBitsToDouble")
    {
        kinds.push(("DMI_LONG_BITS_TO_DOUBLE_INVOKED_ON_INT", HIGH_PRIORITY));
    }
    let method = spot.method.method;
    if opcode == op::INVOKEVIRTUAL
        && (called.name, called.descriptor) == ("next", "()Ljava/lang/Object;")
        && (&*method.name, &*method.descriptor) == ("hasNext", "()Z")
        && spot.stack.depth() > 0
    {
        let item = spot.stack.item(0);
        let item = item.borrow();
        let is_own = item.is_initial_parameter && item.register == 0;
        let priority = if is_own { NORMAL_PRIORITY } else { LOW_PRIORITY };
        kinds.push(("DMI_CALLING_NEXT_FROM_HASNEXT", priority));
    }
    kinds
}

fn find_invisible_annotation(spot: &Spot, called: MemberRef, found: &mut Found) -> Result<()> {
    if spot.at.opcode() != op::INVOKEVIRTUAL
        || (called.name, called.descriptor) != ("isAnnotationPresent", "(Ljava/lang/Class;)Z")
        || spot.stack.depth() == 0
    {
        return Ok(());
    }
    let Some(Constant::String(annotation)) = spot.constant(0) else { return Ok(()) };
    let class = spot.method.class;
    if class.shared.annotation_retention.is_lost(&annotation.replace('/', ".")) {
        let kind = "DMI_ANNOTATION_IS_NOT_VISIBLE_TO_REFLECTION";
        let mut bug = spot.bug(kind, HIGH_PRIORITY);
        let role = ClassAnnotation::ANNOTATION_ROLE;
        bug.annotations.extend([spot.called_method()?, class.described_class(&annotation, role)]);
        found.accumulate(spot, bug);
    }
    Ok(())
}

fn find_useless_thread(spot: &Spot, called: MemberRef, found: &mut Found) {
    let is_plain = matches!(
        called.descriptor,
        "()V" | "(Ljava/lang/String;)V" | "(Ljava/lang/ThreadGroup;Ljava/lang/String;)V"
    );
    if spot.at.opcode() != op::INVOKESPECIAL
        || called.name != "<init>"
        || !has_default_run(spot.method, called.class)
        || !is_plain
    {
        return;
    }
    let object = spot.stack.item(argument_count(called.descriptor));
    if spot.method.method.name != "<init>" || object.borrow().register != 0 {
        found.accumulate(spot, spot.bug("DM_USELESS_THREAD", LOW_PRIORITY));
    }
}

/// `usesDefaultThreadRun`
fn has_default_run(method: &MethodContext, thread: &str) -> bool {
    if thread == THREAD {
        return true;
    }
    let classes = &method.class.shared.classes;
    if classes.is_instance(thread, THREAD) != Ok(true) {
        return false;
    }
    let Ok(class) = classes.java_class(thread) else { return false };
    let Ok(superclasses) = classes.superclasses(&class) else { return false };
    let own = std::iter::once(&class).chain(&superclasses).take_while(|c| c.name != THREAD);
    let mut methods = own.flat_map(|class| &class.methods);
    !methods.any(|m| (&*m.name, &*m.descriptor) == ("run", "()V"))
}

/// `checkMonitorWait`
// TODO: log errors.
fn waits_on_condition(spot: &Spot, called: MemberRef) -> bool {
    let Ok(analyses) = spot.method.analyses() else { return false };
    let Ok(types) = analyses.types() else { return false };
    let cfg = &analyses.cfg;
    let mut here = cfg.locations().filter(|at| cfg.code.position(at.handle) == spot.at.pc());
    let frame = here.find_map(|at| types.at(at).ok().filter(|frame| frame.is_valid()));
    let Some(frame) = frame else { return false };
    let Ok(receiver) = frame.stack_value(arguments_size(called.descriptor)) else { return false };
    let condition = Type::of_class("java.util.concurrent.locks.Condition");
    let classes = &spot.method.class.shared.classes;
    receiver.kind.is_reference() && classes.is_subtype_of(&receiver.kind, &condition) == Ok(true)
}
