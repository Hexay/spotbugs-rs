//! Port of `ConfusedInheritance`: protected fields in final classes.

use super::context::{ClassContext, ACC_FINAL, ACC_PROTECTED};
use crate::bugs::{BugAnnotation, BugInstance, BugReporter, LOW_PRIORITY};
use crate::classfile::reader::Result;

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    if class.class.access & ACC_FINAL == 0 {
        return Ok(());
    }
    for field in class.class.fields.iter().filter(|f| f.access & ACC_PROTECTED != 0) {
        let mut bug = BugInstance::new("CI_CONFUSED_INHERITANCE", LOW_PRIORITY);
        bug.annotations.push(BugAnnotation::Class(class.annotation()));
        bug.annotations.push(BugAnnotation::Field(class.field_annotation(field)));
        bugs.report(bug);
    }
    Ok(())
}
