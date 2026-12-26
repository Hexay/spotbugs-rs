//! The annotations on methods, classes and packages that apply to everything in them.

use super::annotated::{declared_on, is_synthetic_variable, Annotations};
use super::builtin;
use super::resolver::{element, plain_annotation, resolve, resolve_defaults, ECLIPSE_DEFAULT};
use super::{Declaration, Element, NullnessLookup, QualifierId, When, ACC_PRIVATE};
use crate::analysis::{bridged_method, enclosing_class, inner_class_flags, MemberId};
use crate::classfile::annotations::{Annotation, ElementValue};
use crate::classfile::is_synthetic;

const ACC_PUBLIC: u16 = 0x0001;
const ACC_PROTECTED: u16 = 0x0004;
const DEFAULT_ANNOTATION: &str = "edu/umd/cs/findbugs/annotations/DefaultAnnotation";

/// A class or a package. Its name is that of `package-info` for a package.
struct Scope {
    name: String,
    enclosing: Option<String>,
    annotations: Annotations,
}

impl NullnessLookup<'_> {
    pub(super) fn default(
        &self,
        id: QualifierId,
        element: &Element,
        declaration: Option<&Declaration>,
        overrides: bool,
    ) -> Option<When> {
        if declaration.is_some_and(|d| is_synthetic(&d.member)) {
            return None;
        }
        match element {
            Element::Parameter(method, parameter) => {
                self.default_for_parameter(id, (method, *parameter), declaration, overrides)
            }
            _ if overrides => None,
            Element::Field(field) => self.default_in_scopes(id, &field.class, "FIELD"),
            Element::Method(method) if method.name == "<init>" => {
                self.default_in_scopes(id, &method.class, "CONSTRUCTOR")
            }
            Element::Method(method) => self.default_in_scopes(id, &method.class, "METHOD"),
        }
    }

    fn default_for_parameter(
        &self,
        id: QualifierId,
        (method, parameter): (&MemberId, usize),
        declaration: Option<&Declaration>,
        overrides: bool,
    ) -> Option<When> {
        let variable = usize::from(!method.is_static) + parameter;
        let is_constructor = method.name == "<init>";
        if declaration.is_some_and(|d| is_synthetic_variable(&d.class, &d.member, variable))
            || is_constructor && is_anonymous(&method.class)
        {
            return None;
        }
        let own = self.annotations_for_defaults(&Element::Method(method.clone()), declaration);
        if let Some(when) = self.default_from(id, &own, "PARAMETER") {
            return Some(when);
        }
        if overrides {
            return None;
        }
        let access = declaration.map_or(0, |d| d.member.access);
        let is_hidden = access & (ACC_PUBLIC | ACC_PROTECTED) == 0;
        if is_hidden && (method.is_static || is_constructor) {
            let class = self.classes.get(&method.class).ok()?;
            if inner_class_flags(&class).unwrap_or(class.access) & ACC_PRIVATE != 0 {
                let scope = self.scope(&method.class)?;
                return self.default_from(id, &scope.annotations, "PARAMETER");
            }
        }
        self.default_in_scopes(id, &method.class, "PARAMETER")
    }

    /// `getAnnotations`: a bridge method without any has those of the method it was made for.
    fn annotations_for_defaults(
        &self,
        method: &Element,
        declaration: Option<&Declaration>,
    ) -> Annotations {
        let own = self.annotations(method, declaration);
        let bridged = declaration.filter(|_| own.is_empty()).and_then(|d| {
            let member = bridged_method(&d.class, &d.member)?.clone();
            Some(Declaration { class: d.class.clone(), member })
        });
        match bridged {
            Some(to) => {
                let descriptor = to.member.descriptor.clone();
                let id = MemberId {descriptor, ..method.member().clone() };
                self.annotations(&Element::Method(id), Some(&to))
            }
            None => own,
        }
    }

    /// From a class outwards.
    fn default_in_scopes(
        &self,
        id: QualifierId,
        class: &str,
        element_type: &str,
    ) -> Option<When> {
        let mut scope = self.scope(class)?;
        loop {
            if let Some(when) = self.default_from(id, &scope.annotations, element_type) {
                return Some(when);
            }
            let next = match scope.enclosing {
                Some(enclosing) => enclosing,
                None if scope.name.ends_with("package-info") => return None,
                None => {
                    let package = scope.name.rsplit_once('/').map_or("", |(package, _)| package);
                    format!("{package}/package-info")
                }
            };
            scope = self.scope(&next)?;
        }
    }

    /// A missing `package-info` is like an empty one.
    fn scope(&self, name: &str) -> Option<Scope> {
        let mut scope =
            Scope { name: name.to_owned(), enclosing: None, annotations: Annotations::new() };
        match self.classes.get(name) {
            Ok(class) => {
                scope.enclosing = enclosing_class(&class).cloned();
                scope.annotations = declared_on(&class, &class.attributes);
            }
            Err(_) if name.ends_with("/package-info") => {}
            Err(_) => return None,
        }
        builtin::extend(&mut scope.annotations, self.nullness.added.classes.get(name));
        Some(scope)
    }

    fn default_from(
        &self,
        id: QualifierId,
        annotations: &Annotations,
        element_type: &str,
    ) -> Option<When> {
        let qualifiers = resolve_defaults(self.classes, annotations, element_type);
        let suffix = match element_type {
            "FIELD" => Some("ForFields"),
            "METHOD" => Some("ForMethods"),
            "PARAMETER" => Some("ForParameters"),
            _ => None,
        };
        let named = |class: &str| self.named_default(id, annotations.get(&class.to_owned())?);
        self.find(id, &qualifiers)
            .or_else(|| named(DEFAULT_ANNOTATION))
            .or_else(|| named(&format!("{DEFAULT_ANNOTATION}{}", suffix?)))
            .or_else(|| {
                let eclipse = annotations.get(&ECLIPSE_DEFAULT.to_owned())?;
                self.find(id, &resolve(self.classes, eclipse))
            })
    }

    /// `checkFindBugsDefaultAnnotation`
    fn named_default(&self, id: QualifierId, default: &Annotation) -> Option<When> {
        let value = element(default, "value")?;
        let types = match value {
            ElementValue::Array(types) => types.as_slice(),
            single => std::slice::from_ref(single),
        };
        types.iter().find_map(|value| {
            let ElementValue::Class(descriptor) = value else { return None };
            let name = descriptor.strip_prefix('L')?.strip_suffix(';')?;
            self.find(id, &resolve(self.classes, &plain_annotation(name)))
        })
    }
}

/// `ClassDescriptor.isAnonymousClass`
pub fn is_anonymous(class: &str) -> bool {
    class.rsplit_once('$').is_some_and(|(_, name)| name.bytes().all(|b| b.is_ascii_digit()))
}
