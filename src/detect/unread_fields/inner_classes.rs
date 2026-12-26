//! Fields that are only written, among them the references of inner classes to outer objects.

use super::anonymous_classes::AnonymousClasses;
use super::report::{Declared, Report};
use crate::analysis::{MemberId, MissingClass};
use crate::bugs::{
    BugAnnotation, BugInstance, BugReporter, ClassAnnotation, HIGH_PRIORITY, LOW_PRIORITY,
    NORMAL_PRIORITY,
};
use crate::classfile::{Attribute, ClassFile, Member, MemberRef};
use crate::detect::context::{is_synthetic, ACC_PRIVATE, ACC_STATIC};
use crate::types::Type;

pub(super) fn report_write_only(
    report: &Report,
    declared: &Declared,
    anonymous_classes: &mut AnonymousClasses,
    bugs: &mut BugReporter,
) {
    let id = &declared.field.id;
    match id.class.rfind(['$', '+']) {
        Some(dollar) if id.name.starts_with("this$") || id.name.starts_with("this+") => {
            let number = &id.class[dollar + 1..];
            let is_anonymous = dollar > 0 && number.starts_with(char::is_numeric);
            let outer = &id.class[..dollar];
            match may_be_static(report, id, outer, is_anonymous, bugs) {
                Ok(true) => {}
                Ok(false) => return,
                Err(missing) => bugs.report_missing_class(missing),
            }
            report_inner_class(report, id, is_anonymous, anonymous_classes, bugs);
        }
        _ => report_unused(report, declared, bugs),
    }
}

/// Also reports outer classes with a `ThreadLocal` for the inner class.
fn may_be_static(
    report: &Report,
    id: &MemberId,
    outer: &str,
    is_anonymous: bool,
    bugs: &mut BugReporter,
) -> Result<bool, MissingClass> {
    let classes = &report.shared.classes;
    let captures_variable = |field: &Member| {
        field.access & ACC_PRIVATE != 0
            && is_synthetic(field)
            && !field.name.starts_with("this$")
            && field.name.contains('$')
    };
    if is_anonymous && classes.get(&id.class)?.fields.iter().any(captures_variable) {
        return Ok(false);
    }
    let outer_class = classes.java_class(outer)?;
    if signature(&outer_class.attributes).is_some_and(|signature| signature.starts_with('<')) {
        return Ok(false);
    }
    report_deadly_embraces(report, id, &outer_class, bugs)?;
    Ok(!outer_class.fields.iter().any(|field| field.name == "this$0"))
}

fn signature(attributes: &[Attribute]) -> Option<&str> {
    attributes.iter().find_map(|attribute| match attribute {
        Attribute::Signature(signature) => Some(signature.as_str()),
        _ => None,
    })
}

fn report_deadly_embraces(
    report: &Report,
    id: &MemberId,
    outer: &ClassFile,
    bugs: &mut BugReporter,
) -> Result<(), MissingClass> {
    let locals = outer.fields.iter().filter(|field| {
        field.access & ACC_STATIC == 0 && field.descriptor == "Ljava/lang/ThreadLocal;"
    });
    for field in locals {
        // TODO: the original gives up with an exception on a malformed signature.
        let kind = signature(&field.attributes).map(Type::from_generic);
        let Some(Ok(Some(kind))) = kind else { continue };
        for parameter in kind.parameters().unwrap_or_default() {
            let Some(name) = parameter.class_name() else { continue };
            if !report.shared.classes.is_known_subtype(&id.class, &name.replace('.', "/"))? {
                continue;
            }
            let Member { name, descriptor, .. } = field;
            let field = MemberRef { class: &outer.name, name, descriptor };
            let field = MemberId::declared(field, false);
            let point = report.uses.thread_locals_set_in_constructor.get(&field);
            let place = point.and_then(|point| report.place(point));
            let priority = if place.is_none() { NORMAL_PRIORITY } else { HIGH_PRIORITY };
            let mut bug = BugInstance::new("SIC_THREADLOCAL_DEADLY_EMBRACE", priority);
            report.shared.with_class(&id.class, |class| {
                bug.annotations.push(BugAnnotation::Class(class.annotation()));
                bug.annotations.push(class.known_field(&field));
            });
            if let Some((method, line)) = place {
                bug.annotations.extend([method, BugAnnotation::SourceLine(line)]);
            }
            bugs.report(bug);
        }
    }
    Ok(())
}

fn report_inner_class(
    report: &Report,
    id: &MemberId,
    is_anonymous: bool,
    anonymous_classes: &mut AnonymousClasses,
    bugs: &mut BugReporter,
) {
    let name = id.class.replace('/', ".");
    let needs_outer_object = report.uses.needs_outer_object_in_constructor.contains(&name);
    if report.uses.cannot_be_static.contains(&name) || needs_outer_object && is_anonymous {
        return;
    }
    let (kind, priority) = if is_anonymous {
        ("SIC_INNER_SHOULD_BE_STATIC_ANON", LOW_PRIORITY)
    } else if needs_outer_object {
        ("SIC_INNER_SHOULD_BE_STATIC_NEEDS_THIS", LOW_PRIORITY)
    } else {
        ("SIC_INNER_SHOULD_BE_STATIC", NORMAL_PRIORITY)
    };
    let mut bug = BugInstance::new(kind, priority);
    let created = is_anonymous.then(|| anonymous_classes.take(&name)).flatten();
    let role = match created {
        Some(_) => ClassAnnotation::ANONYMOUS_ROLE,
        None => ClassAnnotation::DEFAULT_ROLE,
    };
    let class = report.shared.with_class(&id.class, |class| class.described_class(&id.class, role));
    bug.annotations.extend(class);
    bug.annotations.extend(created.into_iter().flatten());
    bugs.report(bug);
}

fn report_unused(report: &Report, declared: &Declared, bugs: &mut BugReporter) {
    let uses = report.uses;
    let id = &declared.field.id;
    let reflective = i32::from(report.is_reflective(&id.class));
    if uses.constant.contains(id) {
        if !id.is_static {
            bugs.report(report.bug_with_access("SS_SHOULD_BE_STATIC", NORMAL_PRIORITY, id));
        }
        return;
    }
    if uses.of_serializable_or_native_classes.contains(id) {
        return;
    }
    if !uses.written.contains(id) {
        let mut bug = report.bug(unused_kind(declared), NORMAL_PRIORITY + reflective, id);
        declared.lower_if_deprecated(&mut bug);
        bugs.report(bug);
    } else if !declared.is_read_by_framework && !id.name.to_lowercase().contains("guardian") {
        let priority = unread_priority(declared, reflective);
        bugs.report(report.bug_with_access(unread_kind(declared), priority, id));
    }
}

pub(super) fn unused_kind(declared: &Declared) -> &'static str {
    match declared.is_open() {
        true => "UUF_UNUSED_PUBLIC_OR_PROTECTED_FIELD",
        false => "UUF_UNUSED_FIELD",
    }
}

pub(super) fn unread_kind(declared: &Declared) -> &'static str {
    match declared.is_open() {
        true => "URF_UNREAD_PUBLIC_OR_PROTECTED_FIELD",
        false => "URF_UNREAD_FIELD",
    }
}

pub(super) fn unread_priority(declared: &Declared, reflective: i32) -> i32 {
    NORMAL_PRIORITY
        + reflective
        + i32::from(declared.field.id.is_static)
        + i32::from(declared.field.is_final())
}
