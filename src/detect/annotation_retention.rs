//! Port of `NoteAnnotationRetention` and `AnnotationRetentionDatabase`.

use std::collections::HashMap;

use super::context::{dotted_type, ClassContext};
use crate::bugs::BugReporter;
use crate::classfile::annotations::ElementValue;
use crate::classfile::reader::Result;

pub const JAVA_5: u16 = 49;

/// Whether annotations are kept at run time, by dotted name.
#[derive(Default)]
pub struct AnnotationRetention(HashMap<String, bool>);

impl AnnotationRetention {
    /// `lacksRuntimeRetention`; false if that is not known.
    pub fn is_lost(&self, annotation: &str) -> bool {
        self.0.get(annotation) == Some(&false)
    }
}

pub fn visit(
    retention: &mut AnnotationRetention,
    class: &ClassContext,
    _: &mut BugReporter,
) -> Result<()> {
    let is_annotation = |name: &String| name == "java/lang/annotation/Annotation";
    if class.class.major < JAVA_5 || !class.class.interfaces.iter().any(is_annotation) {
        return Ok(());
    }
    let is_kept = class.java_annotations(&class.class.attributes).iter().any(|annotation| {
        let is_runtime = |(name, value): &(String, ElementValue)| {
            name == "value" && matches!(value, ElementValue::Enum { name, .. } if name == "RUNTIME")
        };
        dotted_type(annotation) == "java.lang.annotation.Retention"
            && annotation.elements.iter().any(is_runtime)
    });
    retention.0.insert(class.class_name.clone(), is_kept);
    Ok(())
}
