//! What annotations and built-in tables tell about null: a port of
//! `TypeQualifierNullnessAnnotationDatabase`. The submodules also deal with other type qualifiers.

pub mod annotated;
mod applications;
mod builtin;
mod defaults;
mod inherited;
mod qualifiers;
mod resolver;
mod validation_frames;
mod validators;

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use crate::analysis::{Classes, MemberId, Members};
use crate::classfile::annotations::{Annotation, ElementValue};
use crate::classfile::{ClassFile, Member};
use builtin::Added;
pub use builtin::{read_dereferenced_parameters, read_nonnull_returns};
use qualifiers::Qualifiers;
pub use qualifiers::{QualifierId, QualifierKey, TypeQualifier};
pub use defaults::is_anonymous;
pub use validation_frames::ConstantSource;

pub(crate) const ACC_PRIVATE: u16 = 0x0002;

/// `javax.annotation.meta.When`
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum When {
    Always,
    Unknown,
    Maybe,
    Never,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NullnessAnnotation {
    NonNull,
    CheckForNull,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Element {
    Field(MemberId),
    Method(MemberId),
    Parameter(MemberId, usize),
}

/// Everything here holds for the whole analysis. The tables grow while it runs.
pub struct Nullness {
    added: Added,
    pub qualifiers: Qualifiers,
    /// What applies to elements, for each qualifier.
    known: RefCell<Vec<HashMap<Element, Option<When>>>>,
    /// Whether methods never return null, for those where that is known.
    pub nonnull_returns: RefCell<HashMap<MemberId, bool>>,
    /// The parameters that methods always dereference, one bit for each.
    pub dereferenced: RefCell<HashMap<MemberId, u32>>,
}

#[derive(Clone, Copy)]
pub struct NullnessLookup<'a> {
    pub classes: &'a Classes<'a>,
    pub members: &'a Members,
    pub nullness: &'a Nullness,
}

impl Nullness {
    pub fn new(classes: &Classes, members: &Members) -> Self {
        Self {
            added: Added::load(classes, members),
            qualifiers: Qualifiers::new(classes),
            known: RefCell::default(),
            nonnull_returns: RefCell::new(builtin::nonnull_returns()),
            dereferenced: RefCell::new(builtin::dereferenced_parameters()),
        }
    }
}

impl When {
    fn annotation(self) -> NullnessAnnotation {
        match self {
            Self::Always => NullnessAnnotation::NonNull,
            Self::Maybe | Self::Never => NullnessAnnotation::CheckForNull,
            Self::Unknown => NullnessAnnotation::Unknown,
        }
    }

    fn of(annotation: &Annotation) -> Self {
        let Some(ElementValue::Enum { name, .. }) = resolver::element(annotation, "when") else {
            return Self::Always;
        };
        Self::named(name)
    }

    fn named(name: &str) -> Self {
        match name {
            "UNKNOWN" => Self::Unknown,
            "MAYBE" => Self::Maybe,
            "NEVER" => Self::Never,
            _ => Self::Always,
        }
    }
}

impl Element {
    fn member(&self) -> &MemberId {
        match self {
            Self::Field(member) | Self::Method(member) | Self::Parameter(member, _) => member,
        }
    }
}

/// `assertsFirstParameterIsNonnull`
pub fn asserts_first_parameter(name: &str, descriptor: &str) -> bool {
    let checks = ["checkNonNull", "checkNotNull", "isNotNull", "assertNotNull"];
    let is_check = name == "requireNonNull" || checks.iter().any(|c| c.eq_ignore_ascii_case(name));
    is_check && descriptor.starts_with("(Ljava/lang/Object;")
}

/// A member together with the class file that has it.
struct Declaration {
    class: Rc<ClassFile>,
    member: Member,
}

impl NullnessLookup<'_> {
    pub fn annotation(&self, element: &Element) -> Option<NullnessAnnotation> {
        self.effective(element).map(When::annotation)
    }

    /// `parameterMustBeNonNull`
    pub fn must_be_nonnull(&self, method: &MemberId, parameter: usize) -> bool {
        match self.effective(&Element::Parameter(method.clone(), parameter)) {
            Some(when) => when == When::Always,
            None => parameter == 0 && self.needs_first_parameter(method),
        }
    }

    fn needs_first_parameter(&self, method: &MemberId) -> bool {
        let (name, descriptor) = (method.name.as_str(), method.descriptor.as_str());
        let is_main = name == "main"
            && matches!(descriptor, "([Ljava/lang/String;)V" | "()V")
            && self.access(method) & ACC_PRIVATE == 0;
        let after_first = descriptor.split_once(';').map_or(descriptor, |(_, rest)| rest);
        is_main
            || asserts_first_parameter(name, descriptor)
            || name == "compareTo" && after_first == ")Z" && !method.is_static
    }

    /// `getDirectTypeQualifierAnnotation` for `@Nonnull`
    pub fn direct_annotation(&self, element: &Element) -> Option<When> {
        self.direct(QualifierId::NONNULL, element)
    }

    /// The slashed names of the annotations that an element has, or is known to deserve.
    pub fn annotation_classes(&self, element: &Element) -> Vec<String> {
        let annotations = self.annotations(element, self.declaration(element).as_ref());
        annotations.keys().cloned().collect()
    }

    pub fn effective(&self, element: &Element) -> Option<When> {
        self.effective_for(QualifierId::NONNULL, element)
    }

    fn declaration(&self, element: &Element) -> Option<Declaration> {
        let id = element.member();
        let class = self.classes.get(&id.class).ok().filter(|_| id.is_resolved)?;
        let is_field = matches!(element, Element::Field(_));
        let member = id.find_in(if is_field { &class.fields } else { &class.methods })?.clone();
        Some(Declaration { class, member })
    }

    /// 0 for an unknown method.
    pub fn access(&self, method: &MemberId) -> u16 {
        let declaration = self.declaration(&Element::Method(method.clone()));
        declaration.map_or(0, |found| found.member.access)
    }
}
