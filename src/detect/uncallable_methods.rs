//! Port of `UncallableMethodOfAnonymousClass`.

use std::collections::HashSet;

use super::context::{
    is_synthetic, ClassContext, ACC_ABSTRACT, ACC_FINAL, ACC_PRIVATE, ACC_STATIC,
};
use super::edit_distance::edit_distance;
use super::method_context::MethodContext;
use crate::analysis::{
    has_stubs, is_local_or_anonymous, Classes, FoundMethod, MemberId, MissingClass,
};
use crate::bugs::{
    BugAnnotation, BugInstance, BugReporter, ClassAnnotation, MethodAnnotation, HIGH_PRIORITY,
    NORMAL_PRIORITY,
};
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::classfile::{ClassFile, Member, MemberRef};

const OBJECT: &str = "java/lang/Object";

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    let classes = &class.shared.classes;
    let superclass = classes.problems.check(classes.superclass(class.class)).flatten();
    let Some(superclass) = superclass else { return Ok(()) };
    if !is_local_or_anonymous(&class.class.name) {
        return Ok(());
    }
    for method in &class.class.methods {
        if is_special(class, method)
            || is_injected(class, method)
            || bugs.check_class(is_uncallable(class, method)) != Some(true)
        {
            continue;
        }
        let adds_methods = || {
            let inherited = ordinary_methods(class, &superclass);
            !ordinary_methods(class, class.class).is_subset(&inherited)
        };
        let is_high = superclass.name != OBJECT && adds_methods();
        let priority = if is_high { HIGH_PRIORITY } else { NORMAL_PRIORITY };
        let mut bug = BugInstance::new("UMAC_UNCALLABLE_METHOD_OF_ANONYMOUS_CLASS", priority);
        class.add_class_and_method(method, &mut bug);
        match similar_super_call(class, method)? {
            Some(called) => {
                bug.priority = (bug.priority - 1).max(HIGH_PRIORITY);
                bug.annotations.push(meant_to_override(class, called.id.as_ref()));
            }
            None => add_supertype(class, method, &superclass, &mut bug),
        }
        bugs.report(bug);
    }
    Ok(())
}

fn is_uncallable(
    class: &ClassContext,
    method: &Member,
) -> std::result::Result<bool, MissingClass> {
    let shared = class.shared;
    let (name, descriptor) = (method.name.as_str(), method.descriptor.as_str());
    let member = MemberRef { class: &class.class.name, name, descriptor };
    let is_static = method.access & ACC_STATIC != 0;
    let id = MemberId::declared(member, is_static);
    Ok(!shared.called_methods.is_called(&id)
        && (is_static || !is_inherited(&shared.classes, class.class, method)?))
}

/// `definedInSuperClassOrInterface`
fn is_inherited(
    classes: &Classes,
    class: &ClassFile,
    method: &Member,
) -> std::result::Result<bool, MissingClass> {
    let is_defined_in = |class: &ClassFile| {
        let is_same = |m: &Member| {
            m.access & ACC_STATIC == 0
                && m.name == method.name
                && m.descriptor == method.descriptor
        };
        Ok(class.methods.iter().any(is_same) || is_inherited(classes, class, method)?)
    };
    let Some(superclass) = classes.superclass(class)? else { return Ok(false) };
    if has_stubs(&superclass) || is_defined_in(&superclass)? {
        return Ok(true);
    }
    for interface in classes.interfaces(class)? {
        if is_defined_in(&interface)? {
            return Ok(true);
        }
    }
    Ok(false)
}

fn ordinary_methods<'m>(
    context: &ClassContext,
    class: &'m ClassFile,
) -> HashSet<(&'m str, &'m str)> {
    let ordinary = class.methods.iter().filter(|method| !is_special(context, method));
    ordinary.map(|method| (method.name.as_str(), method.descriptor.as_str())).collect()
}

/// Methods that are called in other ways or not at all. `method` may be one of the superclass, but
/// the original checks whether the visited class is an enum or record.
fn is_special(class: &ClassContext, method: &Member) -> bool {
    let (name, descriptor) = (method.name.as_str(), method.descriptor.as_str());
    is_synthetic(method)
        || method.access & (ACC_PRIVATE | ACC_ABSTRACT) != 0
        || is_generated_by_compiler(class.class, name, descriptor)
        || matches!(name, "<init>" | "<clinit>")
        || descriptor == "()Ljava/lang/Object;" && matches!(name, "readResolve" | "writeReplace")
        || name.encode_utf16().count() < 2
        || name.contains('$')
}

fn is_injected(class: &ClassContext, method: &Member) -> bool {
    class.java_annotations(&method.attributes).iter().any(|a| a.descriptor.contains("inject"))
}

fn is_generated_by_compiler(class: &ClassFile, name: &str, descriptor: &str) -> bool {
    match class.superclass.as_deref() {
        Some("java/lang/Enum") => {
            let own = &class.name;
            name == "values" && descriptor == format!("()[L{own};")
                || name == "valueOf" && descriptor == format!("(Ljava/lang/String;)L{own};")
        }
        Some("java/lang/Record") => {
            class.fields.iter().any(|field| field.name == name) && descriptor.starts_with("()")
        }
        _ => false,
    }
}

/// The last call of a super method that is named almost like the calling method.
fn similar_super_call(class: &ClassContext, method: &Member) -> Result<Option<FoundMethod>> {
    let Some(code) = method.code() else { return Ok(None) };
    let method = MethodContext { class, method, code };
    let mut similar = None;
    for instruction in method.instructions() {
        let instruction = instruction?;
        if instruction.opcode != op::INVOKESPECIAL {
            continue;
        }
        let called = method.member(&instruction)?;
        let called = class.shared.classes.find_invoked_method(called, false);
        let is_similar = |called: &FoundMethod| {
            edit_distance(&called.id.name, &method.method.name) < 4
                && called.id.find_in(&class.class.methods).is_none()
                && called.member().access & ACC_FINAL == 0
        };
        similar = called.filter(is_similar).or(similar);
    }
    Ok(similar)
}

fn add_supertype(
    class: &ClassContext,
    method: &Member,
    superclass: &ClassFile,
    bug: &mut BugInstance,
) {
    let mut supertype = superclass.name.as_str();
    let mut role = ClassAnnotation::SUPERCLASS_ROLE;
    let classes = &class.shared.classes;
    if supertype == OBJECT {
        let interfaces = classes.problems.check(classes.interfaces(class.class));
        if let (Some(_), [interface]) = (interfaces, &*class.class.interfaces) {
            supertype = interface;
            role = ClassAnnotation::IMPLEMENTED_INTERFACE_ROLE;
        }
    }
    let annotation = ClassAnnotation { role, ..class.foreign_class(supertype) };
    bug.annotations.push(BugAnnotation::Class(annotation));

    let Ok(declaring) = classes.get(supertype) else { return };
    let is_match = |m: &&Member| {
        m.access & (ACC_STATIC | ACC_PRIVATE) == 0
            && m.name.to_lowercase() == method.name.to_lowercase()
    };
    let mut matches = declaring.methods.iter().filter(is_match);
    if let (Some(only), None) = (matches.next(), matches.next()) {
        let (name, descriptor) = (only.name.as_str(), only.descriptor.as_str());
        let member = MemberRef { class: supertype, name, descriptor };
        bug.annotations.push(meant_to_override(class, member));
    }
}

fn meant_to_override(class: &ClassContext, method: MemberRef) -> BugAnnotation {
    let role = MethodAnnotation::MEANT_TO_OVERRIDE_ROLE;
    BugAnnotation::Method(MethodAnnotation { role, ..class.called_method(method, false) })
}
