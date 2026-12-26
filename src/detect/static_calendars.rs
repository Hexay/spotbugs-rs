//! Port of `StaticCalendarDetector`: static `Calendar` and `DateFormat` objects, which threads must
//! not share.

use std::rc::Rc;

use super::context::{
    is_main_method, ClassContext, Shared, ACC_FINAL, ACC_PRIVATE, ACC_PROTECTED, ACC_PUBLIC,
    ACC_STATIC,
};
use super::locked_sites::LockedSites;
use super::method_context::MethodContext;
use crate::analysis::{uses_concurrency, Classes, MemberId, MissingClass};
use crate::bugs::{
    BugAccumulator, BugAnnotation, BugInstance, BugReporter, HIGH_PRIORITY, LOW_PRIORITY,
    NORMAL_PRIORITY,
};
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::classfile::{Constant, Member, MemberRef};
use crate::java::JavaHashMap;
use crate::stack::{argument_count, At, OpcodeStack};

/// Fields that are reported when they are used without a lock, or else after the last class.
#[derive(Default)]
pub struct Pending(JavaHashMap<Rc<MemberId>, BugInstance>);

#[derive(Clone, Copy, PartialEq, Eq)]
enum DateClass {
    Calendar,
    DateFormat,
}

impl DateClass {
    fn of(name: &str, classes: &Classes) -> std::result::Result<Option<Self>, MissingClass> {
        Ok(if classes.is_known_subtype(name, "java/util/Calendar")? {
            Some(Self::Calendar)
        } else if classes.is_known_subtype(name, "java/text/DateFormat")? {
            Some(Self::DateFormat)
        } else {
            None
        })
    }
}

pub fn visit(pending: &mut Pending, class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    let is_concurrent = uses_concurrency(class.class);
    for field in &class.class.fields {
        if let Some(bug) = shared_field(class, field, is_concurrent) {
            let Member { name, descriptor, .. } = field;
            let member = MemberRef { class: &class.class.name, name, descriptor };
            let is_static = field.access & ACC_STATIC != 0;
            pending.0.insert(MemberId::declared(member, is_static).into(), bug);
        }
    }
    if !mentions_date_class(class) {
        return Ok(());
    }
    let mut locked = LockedSites::default();
    for method in class.methods_with_code() {
        locked = method.locked_sites().unwrap_or(locked);
        let mut found = BugAccumulator::default();
        let mut scan = method.stack_scan();
        while let Some(at) = scan.next()? {
            if at.opcode() == op::GETSTATIC {
                let field = at.found_field().ok().flatten();
                let is_pending = field.filter(|_| !locked.contains(&at.pc()));
                if let Some(bug) = is_pending.and_then(|field| pending.0.remove(&field.id)) {
                    bugs.report(bug);
                }
            } else if at.opcode() == op::INVOKEVIRTUAL && !locked.contains(&at.pc()) {
                if let Some(bug) = unlocked_call(&method, &at, &scan.stack, is_concurrent)? {
                    found.add(bug, method.accumulated_line_at(at.instruction.pc), bugs);
                }
            }
        }
        found.report(bugs);
    }
    Ok(())
}

fn mentions_date_class(class: &ClassContext) -> bool {
    let constants = &class.class.constants;
    let mut names = constants.iter().filter_map(|constant| match constant {
        Constant::Class(name) => constants.utf8(*name).ok(),
        _ => None,
    });
    names.any(|name| {
        !name.starts_with('[') && matches!(DateClass::of(name, &class.shared.classes), Ok(Some(_)))
    })
}

fn shared_field(class: &ClassContext, field: &Member, is_concurrent: bool) -> Option<BugInstance> {
    let has = |flag| field.access & flag != 0;
    let is_in_enum = class.class.superclass.as_deref() == Some("java/lang/Enum");
    if has(ACC_PRIVATE) || !has(ACC_STATIC) && !is_in_enum || !has(ACC_PUBLIC | ACC_PROTECTED) {
        return None;
    }
    let (_, name) = field.descriptor.split_once('L')?;
    let (kind, change) = match DateClass::of(name.split_once(';')?.0, &class.shared.classes) {
        Ok(Some(DateClass::Calendar)) => ("STCAL_STATIC_CALENDAR_INSTANCE", 1),
        Ok(Some(DateClass::DateFormat)) => ("STCAL_STATIC_SIMPLE_DATE_FORMAT_INSTANCE", 0),
        _ => return None,
    };
    let is_constant = has(ACC_PUBLIC)
        && has(ACC_FINAL)
        && field.name == field.name.to_uppercase()
        && class.class.access & ACC_PUBLIC != 0;
    let priority = if is_constant { HIGH_PRIORITY } else { NORMAL_PRIORITY };
    let mut bug = class.bug(kind, priority + change - i32::from(is_concurrent));
    bug.annotations.push(BugAnnotation::Field(class.field_annotation(field)));
    Some(bug)
}

fn unlocked_call(
    method: &MethodContext,
    at: &At,
    stack: &OpcodeStack,
    is_concurrent: bool,
) -> Result<Option<BugInstance>> {
    let class = method.class;
    let called = class.class.constants.member(at.instruction.index())?;
    if called.class.starts_with('[') {
        return Ok(None);
    }
    let classes = &class.shared.classes;
    let Ok(Some(date_class)) = DateClass::of(called.class, classes) else { return Ok(None) };
    // The original asks this about calendars too, which fails if a supertype is missing.
    if classes.is_known_subtype(called.class, "java/text/DateFormat").is_err() {
        return Ok(None);
    }
    let static_field =
        |item: usize| stack.item(item).borrow().field().filter(|field| field.is_static).cloned();
    let arguments = argument_count(called.descriptor);
    let Some(mut field) = static_field(arguments) else { return Ok(None) };
    let is_initializing = method.method.name == "<clinit>" && field.class == class.class.name;
    if is_initializing || called.name.starts_with("get") {
        return Ok(None);
    }
    if called.name == "equals" && arguments == 1 {
        let Some(other) = static_field(0) else { return Ok(None) };
        field = other;
    }
    let kind = match date_class {
        DateClass::Calendar => "STCAL_INVOKE_ON_STATIC_CALENDAR_INSTANCE",
        DateClass::DateFormat => "STCAL_INVOKE_ON_STATIC_DATE_FORMAT_INSTANCE",
    };
    let is_change = called.name.starts_with("set")
        || matches!(called.name, "format" | "add" | "clear" | "parse" | "applyPattern");
    let priority = match (is_main_method(method.method), is_concurrent) {
        (true, _) => LOW_PRIORITY,
        (_, true) => NORMAL_PRIORITY - i32::from(is_change),
        (_, false) => LOW_PRIORITY - i32::from(is_change),
    };
    let mut bug = method.bug(kind, priority);
    bug.annotations.push(method.called_method(at, stack)?);
    bug.annotations.push(class.known_field(&field));
    Ok(Some(bug))
}

pub fn report(pending: &mut Pending, _: &Shared, bugs: &mut BugReporter) {
    for (_, bug) in pending.0.iter() {
        bugs.report(bug.clone());
    }
}
