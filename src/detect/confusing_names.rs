//! The part of `Naming` that runs after the last class: methods that almost override each other.

use std::collections::{BTreeSet, HashSet};

use super::context::{ClassContext, Shared, ACC_ABSTRACT, ACC_STATIC};
use super::naming::{is_deprecated, Naming};
use crate::analysis::MemberId;
use crate::bugs::{
    BugAnnotation, BugInstance, BugReporter, ClassAnnotation, MethodAnnotation, TypeAnnotation,
    EXP_PRIORITY, HIGH_PRIORITY, LOW_PRIORITY, NORMAL_PRIORITY,
};
use crate::classfile::{Member, MemberRef};
use crate::java::JavaHashMap;
use crate::stack::argument_types;

const METHOD_IS_CALLED: &str =
    "edu.umd.cs.findbugs.detect.Naming$NamingProperty.CONFUSING_METHOD_IS_CALLED";
const METHOD_IS_DEPRECATED: &str =
    "edu.umd.cs.findbugs.detect.Naming$NamingProperty.CONFUSING_METHOD_IS_DEPRECATED";

/// Methods by `canonical_form`.
pub type NamesByForm = JavaHashMap<String, BTreeSet<MethodName>>;

/// An instance method. Sorts like `MethodDescriptor`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct MethodName {
    /// Slashed.
    class: String,
    name: String,
    descriptor: String,
    is_deprecated: bool,
}

impl MethodName {
    pub fn new(class: &str, method: &Member) -> Self {
        Self {
            class: class.to_owned(),
            name: method.name.clone(),
            descriptor: method.descriptor.clone(),
            is_deprecated: is_deprecated(method),
        }
    }

    fn as_ref(&self) -> MemberRef<'_> {
        MemberRef { class: &self.class, name: &self.name, descriptor: &self.descriptor }
    }

    fn is_declared_by(&self, method: &Member) -> bool {
        method.name == self.name
            && method.descriptor == self.descriptor
            && method.access & ACC_STATIC == 0
    }

    fn has_other_case(&self, other: &Self) -> bool {
        self.name != other.name
            && self.name.to_lowercase() == other.name.to_lowercase()
            && without_packages(&self.descriptor) == without_packages(&other.descriptor)
    }

    fn has_other_packages(&self, other: &Self) -> bool {
        self.name == other.name
            && self.descriptor != other.descriptor
            && without_packages(&self.descriptor) == without_packages(&other.descriptor)
    }
}

/// The same for methods that differ in case or in the packages of their argument types only.
pub fn canonical_form(name: &str, descriptor: &str) -> String {
    name.to_lowercase() + &without_packages(descriptor)
}

fn without_packages(descriptor: &str) -> String {
    let end = descriptor.find(')').unwrap_or(descriptor.len());
    let mut short = String::from("(");
    for argument in argument_types(descriptor) {
        match argument.split_once('L').and_then(|(dimensions, class)| {
            Some((dimensions, class.rsplit_once('/')?.1))
        }) {
            Some((dimensions, simple_name)) => {
                short.push_str(dimensions);
                short.push('L');
                short.push_str(simple_name);
            }
            None => short.push_str(argument),
        }
    }
    short + &descriptor[end..]
}

pub fn report(naming: &mut Naming, shared: &Shared, bugs: &mut BugReporter) {
    for (_, methods) in naming.methods.iter_mut() {
        let names: HashSet<_> = methods.iter().map(|m| (&m.name, &m.descriptor)).collect();
        if names.len() <= 1 {
            continue;
        }
        for method in methods.clone() {
            if almost_overrides(&method, methods, shared, bugs) {
                methods.remove(&method);
            }
        }
        let pairs = methods.iter().flat_map(|a| methods.iter().map(move |b| (a, b)));
        let mut confusing = pairs.filter(|(a, b)| a.class != b.class && a.has_other_case(b));
        if let Some((a, b)) = confusing.next() {
            let mut bug = BugInstance::new("NM_CONFUSING", LOW_PRIORITY);
            for method in [a.min(b), a.max(b)] {
                add_method(method, None, shared, &mut bug);
            }
            bugs.report(bug);
        }
    }
}

/// Port of `checkSuper`. Returns whether the method was dealt with.
fn almost_overrides(
    method: &MethodName,
    others: &BTreeSet<MethodName>,
    shared: &Shared,
    bugs: &mut BugReporter,
) -> bool {
    let is_confusing = |other: &&MethodName| {
        method.class != other.class
            && (method.has_other_case(other) || method.has_other_packages(other))
            && shared.classes.is_instance(&method.class, &other.class) == Ok(true)
    };
    let Some(other) = others.iter().find(is_confusing) else { return false };
    let Ok(class) = shared.classes.get(&method.class) else { return false };
    let is_intentional = class.methods.iter().any(|m| other.is_declared_by(m));
    let id = MemberId::declared(method.as_ref(), false);
    let overridden = shared.classes.super_methods(&id);
    let are_all_abstract = overridden.iter().all(|m| m.member().access & ACC_ABSTRACT != 0);
    if !overridden.is_empty() && (is_intentional || are_all_abstract) {
        return false;
    }
    let has_other_case = method.has_other_case(other);
    let kind = match (has_other_case, is_intentional) {
        (true, true) => "NM_VERY_CONFUSING_INTENTIONAL",
        (true, false) => "NM_VERY_CONFUSING",
        (false, true) => "NM_WRONG_PACKAGE_INTENTIONAL",
        (false, false) => "NM_WRONG_PACKAGE",
    };
    let base = if is_intentional { NORMAL_PRIORITY } else { HIGH_PRIORITY };
    let base = base + i32::from(!overridden.is_empty());
    let is_called = !is_intentional && shared.called_methods.is_called(&id);
    let (property, adjusted) = if is_called {
        (Some(METHOD_IS_CALLED), base.max(NORMAL_PRIORITY))
    } else if method.is_deprecated || other.is_deprecated {
        (Some(METHOD_IS_DEPRECATED), base + 1)
    } else {
        (None, base)
    };
    let priority = if shared.is_relaxed { base } else { adjusted };
    let types: Vec<_> = match has_other_case {
        true => vec![None],
        false => argument_types(&method.descriptor)
            .zip(argument_types(&other.descriptor))
            .filter(|(found, expected)| found != expected)
            .map(Some)
            .collect(),
    };
    for types in types {
        let mut bug = BugInstance::new(kind, priority.min(EXP_PRIORITY));
        add_method(method, None, shared, &mut bug);
        let roles = (ClassAnnotation::SUPERCLASS_ROLE, MethodAnnotation::MEANT_TO_OVERRIDE_ROLE);
        add_method(other, Some(roles), shared, &mut bug);
        if let Some((found, expected)) = types {
            add_types(&ClassContext::new(&class, shared), found, expected, &mut bug);
        }
        if is_intentional {
            let member = MemberRef { class: &method.class, ..other.as_ref() };
            let role = MethodAnnotation::OVERRIDDEN_ROLE;
            let context = ClassContext::new(&class, shared);
            let overrider = MethodAnnotation { role, ..context.called_method(member, false) };
            bug.annotations.push(BugAnnotation::Method(overrider));
        }
        bug.properties.extend(property.map(|name| (name, "true".to_owned())));
        bugs.report(bug);
    }
    true
}

fn add_types(class: &ClassContext, found: &str, expected: &str, bug: &mut BugInstance) {
    for (descriptor, role) in
        [(found, TypeAnnotation::FOUND_ROLE), (expected, TypeAnnotation::EXPECTED_ROLE)]
    {
        if let BugAnnotation::Type(annotation) = class.type_annotation(descriptor) {
            bug.annotations.push(BugAnnotation::Type(TypeAnnotation { role, ..annotation }));
        }
    }
}

/// Adds the class and the method, by default with their usual roles.
fn add_method(
    method: &MethodName,
    roles: Option<(&'static str, &'static str)>,
    shared: &Shared,
    bug: &mut BugInstance,
) {
    let Ok(class) = shared.classes.get(&method.class) else { return };
    let class = ClassContext::new(&class, shared);
    let (class_role, method_role) =
        roles.unwrap_or((ClassAnnotation::DEFAULT_ROLE, MethodAnnotation::DEFAULT_ROLE));
    let annotation = ClassAnnotation { role: class_role, ..class.annotation() };
    bug.annotations.push(BugAnnotation::Class(annotation));
    let called = class.called_method(method.as_ref(), false);
    bug.annotations.push(BugAnnotation::Method(MethodAnnotation { role: method_role, ..called }));
}

#[cfg(test)]
mod tests {
    use super::without_packages;

    #[test]
    fn keeps_the_package_of_the_return_type() {
        let descriptor = "(I[La/b/C;LD;[[J)La/b/E;";
        assert_eq!(without_packages(descriptor), "(I[LC;LD;[[J)La/b/E;");
    }
}
