//! Port of `CheckImmutableAnnotation`, which finds nothing unless another detector makes the
//! original collect the annotations it depends on.

use super::context::{ClassContext, ACC_FINAL, ACC_VOLATILE};
use crate::bugs::{BugAnnotation, BugInstance, BugReporter, NORMAL_PRIORITY};
use crate::classfile::reader::Result;

const ACC_TRANSIENT: u16 = 0x0080;

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    if !class.shared.jcip_annotations.has(&class.class.name, "Immutable") {
        return Ok(());
    }
    for field in &class.class.fields {
        if field.access & (ACC_FINAL | ACC_TRANSIENT | ACC_VOLATILE) == 0 {
            let kind = "JCIP_FIELD_ISNT_FINAL_IN_IMMUTABLE_CLASS";
            let mut bug = BugInstance::new(kind, NORMAL_PRIORITY);
            bug.annotations.push(BugAnnotation::Class(class.annotation()));
            bug.annotations.push(BugAnnotation::Field(class.field_annotation(field)));
            bugs.report(bug);
        }
    }
    Ok(())
}
