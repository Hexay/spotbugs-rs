//! Port of `FindHiddenMethod`: static methods that hide one of a superclass.

use super::context::{is_main_method, ClassContext, ACC_PRIVATE, ACC_STATIC, ACC_SYNTHETIC};
use crate::bugs::{BugAnnotation, BugReporter, ClassAnnotation, NORMAL_PRIORITY};
use crate::classfile::reader::Result;

// TODO: fail like the original when a native method hides another.
pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    let classes = &class.shared.classes;
    let superclasses = classes.problems.check(classes.superclasses(class.class));
    let Some(superclasses) = superclasses else { return Ok(()) };
    for context in class.methods_with_code() {
        let method = context.method;
        if method.access & (ACC_STATIC | ACC_PRIVATE | ACC_SYNTHETIC) != ACC_STATIC
            || is_main_method(method)
            || method.name == "<clinit>"
            || method.name.contains("access$")
            || method.name.contains("class$")
        {
            continue;
        }
        for superclass in &superclasses {
            let mut inherited = superclass.methods.iter();
            if !inherited.any(|m| m.name == method.name && m.descriptor == method.descriptor) {
                continue;
            }
            let mut bug = class.bug_in_entire_method("HSM_HIDING_METHOD", NORMAL_PRIORITY, method);
            bug.annotations.extend([
                class.described_class(&superclass.name, ClassAnnotation::SUPERCLASS_ROLE),
                BugAnnotation::SourceLine(context.source_line_at(0)),
            ]);
            bugs.report(bug);
        }
    }
    Ok(())
}
