//! Port of `FindIncreasedAccessibilityOfMethods`.

use std::cell::LazyCell;

use super::context::{ClassContext, ACC_PRIVATE, ACC_PROTECTED, ACC_PUBLIC};
use crate::bugs::{BugAnnotation, BugReporter, LOW_PRIORITY};
use crate::classfile::reader::Result;
use crate::classfile::Member;

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    let classes = &class.shared.classes;
    let is_cloneable = LazyCell::new(|| {
        let implements = classes.implements(&class.class.name, "java/lang/Cloneable");
        classes.problems.check(implements).unwrap_or(false)
    });
    let superclasses = LazyCell::new(|| classes.problems.check(classes.superclasses(class.class)));
    for method in &class.class.methods {
        let is_clone = method.name == "clone" && method.descriptor == "()Ljava/lang/Object;";
        if method.access & ACC_PRIVATE != 0
            || !class.is_user_generated_method(method)
            || *is_cloneable && is_clone
            || matches!(method.name.as_str(), "<init>" | "<clinit>")
        {
            continue;
        }
        let Some(superclasses) = &*superclasses else { return Ok(()) };
        let is_overridden =
            |m: &&Member| m.name == method.name && m.descriptor == method.descriptor;
        let mut inherited = superclasses.iter().flat_map(|class| &class.methods);
        let Some(overridden) = inherited.find(is_overridden) else { continue };
        let accessibilities = match (accessibility(overridden), accessibility(method)) {
            pair @ (("package private", "public" | "protected") | ("protected", "public")) => pair,
            _ => continue,
        };
        let kind = "IAOM_DO_NOT_INCREASE_METHOD_ACCESSIBILITY";
        let mut bug = class.bug_in_entire_method(kind, LOW_PRIORITY, method);
        bug.annotations.push(BugAnnotation::string(accessibilities.0));
        bug.annotations.push(BugAnnotation::string(accessibilities.1));
        bugs.report(bug);
    }
    Ok(())
}

fn accessibility(method: &Member) -> &'static str {
    match method.access {
        access if access & ACC_PUBLIC != 0 => "public",
        access if access & ACC_PROTECTED != 0 => "protected",
        access if access & ACC_PRIVATE != 0 => "private",
        _ => "package private",
    }
}
