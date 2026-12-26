//! Port of `NoteCheckReturnValueAnnotations`. The original also looks for annotations like
//! `DefaultAnnotationForMethods`, but takes the descriptors in them for class names.

use std::collections::HashMap;

use super::CheckReturn;
use crate::analysis::MemberId;
use crate::bugs::BugReporter;
use crate::classfile::annotations::{Annotation, ElementValue};
use crate::classfile::reader::Result;
use crate::classfile::{Attribute, MemberRef};
use crate::detect::annotation_retention::JAVA_5;
use crate::detect::context::{dotted_type, ClassContext, ACC_STATIC};

/// Annotations by method, and by the slashed name of the class or `package-info` they apply to.
#[derive(Default)]
pub struct Notes {
    pub methods: HashMap<MemberId, CheckReturn>,
    pub classes: HashMap<String, CheckReturn>,
}

pub fn visit(notes: &mut Notes, class: &ClassContext, _: &mut BugReporter) -> Result<()> {
    let file = class.class;
    if file.major < JAVA_5 {
        return Ok(());
    }
    // An annotation on a field counts as one on the class.
    for field in &file.fields {
        notes.classes.extend(found_in(class, &field.attributes).map(|kind| (file.name.clone(), kind)));
    }
    for method in &file.methods {
        let id = MemberRef {
            class: &file.name,
            name: &method.name,
            descriptor: &method.descriptor,
        };
        let id = MemberId::declared(id, method.access & ACC_STATIC != 0);
        notes.methods.extend(found_in(class, &method.attributes).map(|kind| (id, kind)));
    }
    notes.classes.extend(found_in(class, &file.attributes).map(|kind| (file.name.clone(), kind)));
    Ok(())
}

/// The last one counts.
fn found_in(class: &ClassContext, attributes: &[Attribute]) -> Option<CheckReturn> {
    let annotations = class.java_annotations(attributes);
    annotations.iter().filter_map(kind_of).next_back()
}

fn kind_of(annotation: &Annotation) -> Option<CheckReturn> {
    let name = dotted_type(annotation);
    let element = |name: &str| {
        let mut elements = annotation.elements.iter().rev();
        elements.find(|(known, _)| known == name).map(|(_, value)| value)
    };
    match (name.as_str(), name.rsplit('.').next()?) {
        ("javax.annotation.CheckReturnValue", _) => match element("when") {
            Some(ElementValue::Enum { name, .. }) => match name.as_str() {
                "NEVER" | "UNKNOWN" => Some(CheckReturn::Ignore),
                "MAYBE" => Some(CheckReturn::MediumBadPractice),
                "ALWAYS" => Some(CheckReturn::High),
                _ => None,
            },
            _ => Some(CheckReturn::Medium),
        },
        ("edu.umd.cs.findbugs.annotations.CheckReturnValue", _) => match element("priority") {
            Some(value @ ElementValue::Constant { tag: b's', .. }) => {
                let priority = value.as_str()?;
                let levels = ["HIGH", "MEDIUM", "LOW"];
                // TODO: log the exception for any other text.
                CheckReturn::by_name(levels.iter().find(|level| priority.ends_with(**level))?)
            }
            _ => Some(CheckReturn::Medium),
        },
        (_, "CheckReturnValue") => Some(CheckReturn::Medium),
        (_, "CanIgnoreReturnValue") => Some(CheckReturn::Ignore),
        _ => None,
    }
}
