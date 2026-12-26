use super::{Found, Spot};
use crate::bugs::{
    BugAnnotation, IntAnnotation, LocalVariableAnnotation, MethodAnnotation, HIGH_PRIORITY,
    LOW_PRIORITY, NORMAL_PRIORITY,
};
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::classfile::MemberRef;
use crate::stack::{Constant, Item};

pub fn visit(spot: &Spot, found: &mut Found) -> Result<()> {
    let Some(called) = spot.called else { return Ok(()) };
    let opcode = spot.at.opcode();
    let is_set_constructor = opcode == op::INVOKESPECIAL
        && (called.name, called.descriptor) == ("<init>", "(Ljava/util/Collection;)V")
        && called.class.contains("Set");
    let is_addition = matches!(opcode, op::INVOKEVIRTUAL | op::INVOKEINTERFACE)
        && (called.name, called.descriptor) == ("addAll", "(Ljava/util/Collection;)Z");
    if is_set_constructor || is_addition {
        find_reused_entries(spot, found)?;
    }
    if opcode == op::INVOKEVIRTUAL
        && (called.name, called.descriptor) == ("hashCode", "()I")
        && spot.stack.depth() > 0
    {
        let item = spot.stack.item(0);
        let item = item.borrow();
        if item.signature.starts_with('[') {
            let mut bug = spot.bug("DMI_INVOKING_HASHCODE_ON_ARRAY", NORMAL_PRIORITY);
            bug.annotations.extend(spot.method.value_source(&item, spot.pc()));
            bug.annotations.push(spot.line());
            found.report(bug);
        }
    }
    find_bad_month(spot, called, found)?;
    if opcode == op::INVOKESTATIC {
        find_assertion_in_thread(spot, called, found);
    }
    Ok(())
}

fn find_reused_entries(spot: &Spot, found: &mut Found) -> Result<()> {
    let item = spot.stack.item(0);
    let item = item.borrow();
    let Some(source) = item.returned_by().filter(|method| &*method.name == "entrySet") else {
        return Ok(());
    };
    let priority = match &*source.class {
        "java/util/Map" => NORMAL_PRIORITY,
        "java/util/EnumMap" | "java/util/IdentityHashMap" => HIGH_PRIORITY,
        _ => LOW_PRIORITY,
    };
    let mut bug = spot.bug("DMI_ENTRY_SETS_MAY_REUSE_ENTRY_OBJECTS", priority);
    bug.annotations.push(spot.method.class.known_method(source, MethodAnnotation::CALLED_ROLE));
    bug.annotations.push(spot.called_method()?);
    bug.annotations.extend(spot.method.value_source(&item, spot.pc()));
    bug.annotations.push(spot.line());
    found.report(bug);
    Ok(())
}

fn find_bad_month(spot: &Spot, called: MemberRef, found: &mut Found) -> Result<()> {
    let opcode = spot.at.opcode();
    let depth = spot.stack.depth();
    let is_date = opcode == op::INVOKEVIRTUAL
        && depth > 0
        && matches!(called.class, "java/util/Date" | "java/sql/Date")
        && (called.name, called.descriptor) == ("setMonth", "(I)V");
    let is_calendar = depth > 1
        && called.descriptor.starts_with("(III")
        && matches!(
            (opcode, called.class, called.name),
            (op::INVOKEVIRTUAL, "java/util/Calendar", "set")
                | (op::INVOKESPECIAL, "java/util/GregorianCalendar", "<init>")
        );
    let (offset, priority) = match (is_date, is_calendar) {
        (true, _) => (0, HIGH_PRIORITY),
        (_, true) => (called.descriptor.len() - 5, NORMAL_PRIORITY),
        _ => return Ok(()),
    };
    let Some(Constant::Int(value)) = spot.stack.item(offset).borrow().constant else {
        return Ok(());
    };
    if (0..=11).contains(&value) {
        return Ok(());
    }
    let mut bug = spot.bug("DMI_BAD_MONTH", priority);
    let role = IntAnnotation::VALUE_ROLE;
    bug.annotations.push(BugAnnotation::Int(IntAnnotation { value, role }));
    bug.annotations.push(spot.called_method()?);
    bug.annotations.push(spot.line());
    found.report(bug);
    Ok(())
}

fn find_assertion_in_thread(spot: &Spot, called: MemberRef, found: &mut Found) {
    let class = spot.method.class;
    let classes = &class.shared.classes;
    let is_a = |supertype| classes.is_subtype(&class.class.name, supertype);
    if !(called.name.starts_with("assert") || called.name.starts_with("fail"))
        || spot.method.method.name != "run"
        || !is_a("java/lang/Runnable")
        || is_caught(spot)
    {
        return;
    }
    let extends_junit = || {
        let class = classes.problems.check(classes.java_class(called.class));
        let superclass = class.as_ref().and_then(|class| class.superclass.as_deref());
        superclass.is_some_and(|name| name.starts_with("junit"))
    };
    if called.class.starts_with("junit") || extends_junit() {
        let priority = if is_a("java/lang/Thread") { NORMAL_PRIORITY } else { LOW_PRIORITY };
        let kind = "IJU_ASSERT_METHOD_INVOKED_FROM_RUN_METHOD";
        found.accumulate(spot, spot.bug(kind, priority));
    }
}

fn is_caught(spot: &Spot) -> bool {
    let constants = &spot.method.class.class.constants;
    spot.method.code.handlers.iter().any(|handler| {
        let is_around =
            (usize::from(handler.start_pc)..=usize::from(handler.end_pc)).contains(&spot.pc());
        let caught = constants.class_name(handler.catch_type).ok();
        is_around
            && matches!(
                caught,
                Some("java/lang/Throwable" | "java/lang/Error" | "java/lang/AssertionFailureError")
            )
    })
}

/// Looks for arrays that become strings.
pub fn find_array_text(spot: &Spot, found: &mut Found) -> Result<()> {
    if spot.stack.depth() == 0 || !makes_text(spot)? {
        return Ok(());
    }
    let item = spot.stack.item(0);
    let item = item.borrow();
    if !item.signature.starts_with('[') {
        return Ok(());
    }
    let priority = if is_debugging(spot, &item) { NORMAL_PRIORITY } else { HIGH_PRIORITY };
    let sources = array_sources(spot, &item);
    let kind = if sources.is_empty() {
        "DMI_INVOKING_TOSTRING_ON_ANONYMOUS_ARRAY"
    } else {
        "DMI_INVOKING_TOSTRING_ON_ARRAY"
    };
    let mut bug = spot.bug(kind, priority);
    bug.annotations.extend(sources);
    found.accumulate(spot, bug);
    Ok(())
}

fn makes_text(spot: &Spot) -> Result<bool> {
    let Some(called) = spot.called else {
        let instruction = &spot.at.instruction;
        let constants = &spot.method.class.class.constants;
        return Ok(instruction.opcode == op::INVOKEDYNAMIC
            && constants.call_site(instruction.index())?.0 == "makeConcatWithConstants");
    };
    let MemberRef { class, name, descriptor } = called;
    Ok(match spot.at.opcode() {
        op::INVOKEVIRTUAL => match name {
            "toString" => descriptor == "()Ljava/lang/String;",
            "append" => matches!(
                (class, descriptor),
                ("java/lang/StringBuilder", "(Ljava/lang/Object;)Ljava/lang/StringBuilder;")
                    | ("java/lang/StringBuffer", "(Ljava/lang/Object;)Ljava/lang/StringBuffer;")
            ),
            "print" | "println" => descriptor == "(Ljava/lang/Object;)V",
            _ => false,
        },
        op::INVOKESTATIC => {
            (name, descriptor) == ("valueOf", "(Ljava/lang/Object;)Ljava/lang/String;")
        }
        _ => false,
    })
}

fn is_debugging(spot: &Spot, array: &Item) -> bool {
    let is_in_handler = || {
        let mut starts = spot.method.code.handlers.iter().map(|h| usize::from(h.handler_pc));
        starts.any(|start| (start..=start + 30).contains(&spot.pc()))
    };
    let is_for_debugging = |offset| {
        let item = spot.stack.item(offset);
        let item = item.borrow();
        item.signature.contains("Logger")
            || item.signature.contains("Exception")
            || item.field().is_some_and(|field| {
                field.is_static
                    && &*field.class == "java/lang/System"
                    && matches!(&*field.name, "out" | "err")
                    && &*field.descriptor == "Ljava/io/PrintStream;"
            })
    };
    &*array.signature == "[Ljava/lang/StackTraceElement;"
        || is_in_handler()
        || (1..spot.stack.depth()).any(is_for_debugging)
}

fn array_sources(spot: &Spot, item: &Item) -> Vec<BugAnnotation> {
    let method = spot.method;
    let class = method.class;
    let field = item.field().map(|field| BugAnnotation::Field(class.loaded_field(field)));
    if item.register != -1 {
        let pc = spot.at.pc();
        let variable = method.local_variable(item.register, pc, pc - 1);
        let is_named = variable.role == LocalVariableAnnotation::NAMED_ROLE;
        let variable = Some(BugAnnotation::LocalVariable(variable));
        let sources = if is_named { [variable, field] } else { [field, variable] };
        return sources.into_iter().flatten().collect();
    }
    let returned = || {
        let role = MethodAnnotation::RETURN_VALUE_ROLE;
        item.returned_by().map(|method| class.known_method(method, role))
    };
    field.or_else(returned).into_iter().collect()
}
