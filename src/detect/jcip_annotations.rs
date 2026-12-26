//! Port of `NoteJCIPAnnotation` and `JCIPAnnotationDatabase`: how classes and fields are meant to
//! be used by threads, as far as another detector asks.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use super::context::{dotted_type, ClassContext, ACC_STATIC};
use crate::analysis::MemberId;
use crate::bugs::BugReporter;
use crate::classfile::annotations::Annotation;
use crate::classfile::reader::Result;
use crate::classfile::MemberRef;

const JAVA_5: u16 = 49;
const PACKAGES: [&str; 3] =
    ["net.jcip.annotations.", "javax.annotation.concurrent.", "jakarta.annotation.concurrent."];

#[derive(Default)]
pub struct JcipAnnotations {
    /// Simple names of the annotations, by the slashed name of the class.
    classes: HashMap<String, HashSet<String>>,
    guarded_by_this: HashSet<Rc<MemberId>>,
}

impl JcipAnnotations {
    /// `class` is slashed.
    pub fn has(&self, class: &str, annotation: &str) -> bool {
        self.classes.get(class).is_some_and(|known| known.contains(annotation))
    }

    pub fn is_guarded_by_this(&self, field: &MemberId) -> bool {
        self.guarded_by_this.contains(field)
    }
}

pub fn visit(
    found: &mut JcipAnnotations,
    class: &ClassContext,
    _: &mut BugReporter,
) -> Result<()> {
    if class.class.major < JAVA_5 {
        return Ok(());
    }
    for annotation in class.java_annotations(&class.class.attributes) {
        if let Some(name) = simple_name(&annotation) {
            found.classes.entry(class.class.name.clone()).or_default().insert(name);
        }
    }
    for field in &class.class.fields {
        let annotations = class.java_annotations(&field.attributes);
        let is_guard = |a: &&Annotation| simple_name(a).as_deref() == Some("GuardedBy");
        // The last one counts.
        if annotations.iter().rfind(is_guard).is_some_and(names_this) {
            let name = field.name.as_str();
            let field_ref =
                MemberRef { class: &class.class.name, name, descriptor: &field.descriptor };
            let id = MemberId::declared(field_ref, field.access & ACC_STATIC != 0);
            found.guarded_by_this.insert(id.into());
        }
    }
    Ok(())
}

fn simple_name(annotation: &Annotation) -> Option<String> {
    let name = dotted_type(annotation);
    PACKAGES.iter().find_map(|package| name.strip_prefix(package)).map(str::to_owned)
}

fn names_this(guard: &Annotation) -> bool {
    guard.elements.iter().any(|(name, value)| name == "value" && value.as_str() == Some("this"))
}
