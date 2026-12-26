//! Port of `UnreadFields`: fields that are never read, never written or only set to null.

mod accessors;
mod anonymous_classes;
mod field_uses;
mod inner_classes;
mod method_visit;
mod null_only;
mod reflective_access;
mod reflective_report;
mod report;
mod static_writes;

use std::collections::HashSet;
use std::rc::Rc;

use super::context::{
    dotted_type, ClassContext, Shared, ACC_ABSTRACT, ACC_ENUM, ACC_PROTECTED, ACC_PUBLIC,
    ACC_STATIC,
};
use super::detector::Visitor;
use crate::analysis::MemberId;
use crate::bugs::BugReporter;
use crate::classfile::reader::Result;
use crate::classfile::{Attribute, ClassFile, Member, MemberRef};
use anonymous_classes::AnonymousClasses;
use method_visit::MethodVisit;
use reflective_access::ReflectiveAccesses;

pub use field_uses::FieldUses;

const ACC_NATIVE: u16 = 0x0100;
const OBJECT: &str = "java/lang/Object";

#[derive(Default)]
pub struct UnreadFields {
    anonymous_classes: AnonymousClasses,
    reflective: ReflectiveAccesses,
}

/// What is known about the visited class.
#[derive(Default)]
struct ClassState {
    /// Without `serialVersionUID`.
    fields: Vec<Rc<MemberId>>,
    /// Name and descriptor of methods.
    called_from_constructors: HashSet<(String, String)>,
    has_open_constructor: bool,
    has_self_call_in_constructor: bool,
}

impl Visitor for UnreadFields {
    fn prepare(&mut self, shared: &mut Shared) {
        shared.stack.fields.knows_unread_fields = true;
    }

    fn visit(&mut self, class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
        let uses = &mut *class.shared.field_uses.borrow_mut();
        note_class(class, uses);
        let mut state = ClassState::default();
        for field in &class.class.fields {
            note_field(class, field, &mut state, uses);
        }
        for method in &class.class.methods {
            if method.name == "<init>" && method.access & (ACC_PUBLIC | ACC_PROTECTED) != 0 {
                state.has_open_constructor = true;
            }
            if let Some(method) = class.method_with_code(method) {
                MethodVisit::new(&method, &mut state, uses, self).run(bugs)?;
            }
        }
        finish_class(class, state, uses);
        Ok(())
    }

    fn finish(self: Box<Self>, shared: &mut Shared, bugs: &mut BugReporter) {
        report::report(*self, shared, bugs);
    }
}

fn note_class(class: &ClassContext, uses: &mut FieldUses) {
    let ClassFile { access, superclass, .. } = class.class;
    let superclass = superclass.as_deref().unwrap_or(OBJECT).replace('/', ".");
    let name = || class.class_name.clone();
    if access & ACC_ABSTRACT != 0 {
        uses.abstract_classes.insert(name());
    } else {
        uses.with_concrete_subclass.insert(superclass.clone());
    }
    uses.scanned_classes.insert(name());
    if superclass.contains(['$', '+']) || is_within_anonymous_class(&class.class_name) {
        uses.cannot_be_static.extend([name(), superclass]);
    }
    let annotations = class.java_annotations(&class.class.attributes);
    if annotations.iter().any(|a| a.descriptor == "Lorg/junit/jupiter/api/Nested;") {
        uses.cannot_be_static.insert(name());
    }
}

/// `[$][0-9].*[$]`
fn is_within_anonymous_class(name: &str) -> bool {
    let bytes = name.as_bytes();
    let start = bytes.windows(2).position(|pair| pair[0] == b'$' && pair[1].is_ascii_digit());
    start.is_some_and(|start| bytes[start + 2..].contains(&b'$'))
}

fn note_field(
    class: &ClassContext,
    field: &Member,
    state: &mut ClassState,
    uses: &mut FieldUses,
) {
    let Member { name, descriptor, access, attributes } = field;
    let member = MemberRef { class: &class.class.name, name, descriptor };
    let id = Rc::new(MemberId::declared(member, access & ACC_STATIC != 0));
    if name != "serialVersionUID" {
        state.fields.push(id.clone());
        if name == "_jspx_dependants" {
            uses.container_fields.insert(id.clone());
        }
    }
    if matches!(
        descriptor.as_str(),
        "Lorg/openqa/selenium/RenderedWebElement;" | "Lorg/openqa/selenium/WebElement;"
    ) {
        uses.container_fields.insert(id.clone());
    }
    for annotation in class.java_annotations(attributes).iter().map(dotted_type) {
        if is_injection(&annotation) {
            uses.container_fields.insert(id.clone());
        }
        let is_known = annotation.starts_with("edu.umd.cs.findbugs")
            || annotation.starts_with("javax.lang")
            || annotation.ends_with("SuppressWarnings")
            || annotation.ends_with("SuppressFBWarnings");
        if !is_known {
            uses.unknown_annotations.entry(id.clone()).or_default().push(annotation);
        }
    }
    if attributes.iter().any(|a| matches!(a, Attribute::ConstantValue(_))) {
        uses.constant.insert(id.clone());
        uses.written.insert(id);
    }
}

/// `isInjectionAttribute`
fn is_injection(annotation: &str) -> bool {
    const PACKAGES: [&str; 9] = [
        "javax.annotation.",
        "jakarta.annotation.",
        "javax.ejb",
        "jakarta.ejb",
        "javax.persistence",
        "jakarta.persistence",
        "org.nuxeo.common.xmap.annotation",
        "com.google.gwt.uibinder.client",
        "org.springframework.beans.factory.annotation",
    ];
    const ANNOTATIONS: [&str; 5] = [
        "org.apache.tapestry5.annotations.Persist",
        "org.jboss.seam.annotations.In",
        "javax.ws.rs.core.Context",
        "jakarta.ws.rs.core.Context",
        "javafx.fxml.FXML",
    ];
    let is_hashed_bind = || {
        annotation.starts_with("com.google.")
            && annotation.ends_with(".Bind")
            && crate::java::string_hash(annotation) == -243168318
    };
    let last_part = annotation.rsplit('.').next().unwrap_or(annotation);
    PACKAGES.iter().any(|package| annotation.starts_with(package))
        || ANNOTATIONS.contains(&annotation)
        || annotation.ends_with("SpringBean")
        || is_hashed_bind()
        || last_part.starts_with("Inject")
}

/// `containsSpecialAnnotation`, for a descriptor.
fn is_read_by_framework(annotation: &str) -> bool {
    const ANNOTATIONS: [&str; 8] = [
        "Lcom/google/gson/annotations/SerializedName;",
        "Ljavax/xml/bind/annotation/XmlElement;",
        "Ljavax/xml/bind/annotation/XmlAttribute;",
        "Ljavax/xml/bind/annotation/XmlValue;",
        "Ljakarta/xml/bind/annotation/XmlElement;",
        "Ljakarta/xml/bind/annotation/XmlAttribute;",
        "Ljakarta/xml/bind/annotation/XmlValue;",
        "Lorg/junit/jupiter/api/extension/RegisterExtension;",
    ];
    ANNOTATIONS.contains(&annotation)
}

fn finish_class(class: &ClassContext, state: ClassState, uses: &mut FieldUses) {
    let has_native_methods = class.class.methods.iter().any(|m| m.access & ACC_NATIVE != 0);
    let is_enum = class.class.access & ACC_ENUM != 0;
    let fields = || state.fields.iter().cloned();
    if has_native_methods {
        uses.of_native_classes.extend(fields());
    }
    if has_native_methods || is_serializable(class) && !is_enum {
        uses.of_serializable_or_native_classes.extend(fields());
    }
    if state.has_self_call_in_constructor {
        let FieldUses { written_in_constructor, written_in_initialization, .. } = uses;
        let others = fields().filter(|field| !written_in_constructor.contains(field));
        written_in_initialization.extend(others);
    }
}

fn is_serializable(class: &ClassContext) -> bool {
    let ClassFile { name, superclass, interfaces, .. } = class.class;
    let is_marker = |name: &String| name == "java/io/Serializable" || name == "java/io/Externalizable";
    if interfaces.iter().any(is_marker) {
        return true;
    }
    let has_supertypes =
        superclass.as_deref().is_some_and(|name| name != OBJECT) || !interfaces.is_empty();
    // Asking for all subtypes fixes the answer that later detectors get.
    let Shared { subtypes, classes, .. } = class.shared;
    has_supertypes
        && ["java/io/Serializable", "java/io/Externalizable", "java/rmi/Remote"]
            .iter()
            .any(|supertype| subtypes.all_in_order(classes, supertype).contains(name))
}
