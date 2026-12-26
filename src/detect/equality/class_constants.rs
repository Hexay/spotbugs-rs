//! The bug about an `equals` method that compares `getClass()` with a constant, which cannot work
//! for the subclasses that inherit it.

use super::EQUALS;
use crate::bugs::{BugInstance, BugReporter, ClassAnnotation, HIGH_PRIORITY, NORMAL_PRIORITY};
use crate::classfile::MemberRef;
use crate::detect::context::Shared;
use crate::detect::method_context::MethodContext;

pub fn class_constant_bug(method: &MethodContext, bugs: &mut BugReporter) -> BugInstance {
    let class = method.class;
    let Shared { classes, subtypes, .. } = class.shared;
    let (name, descriptor) = EQUALS;
    let mut bug = method.bug("EQ_GETCLASS_AND_CLASS_CONSTANT", NORMAL_PRIORITY);
    let mut priority = NORMAL_PRIORITY;
    for subtype in subtypes.direct(classes, &class.class.name) {
        if classes.get(&subtype).is_err() {
            bugs.report_missing_class(&subtype);
            continue;
        }
        let equals = MemberRef { class: &subtype, name, descriptor };
        if classes.find_declared_method(equals, false).is_none() {
            let role = ClassAnnotation::SUBCLASS_ROLE;
            bug.annotations.push(class.described_class(&subtype, role));
            // This also undoes what a synthetic method adds to the priority.
            priority -= 1;
            bug.priority = priority.max(HIGH_PRIORITY);
        }
    }
    bug
}
