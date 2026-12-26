//! Port of `CheckRelaxingNullnessAnnotation`: overriding methods whose annotations promise less, or
//! demand more, than those of the method they override.

use std::collections::{BTreeMap, HashSet, VecDeque};
use std::rc::Rc;

use super::context::{ClassContext, ACC_STATIC};
use crate::analysis::{Classes, MemberId};
use crate::bugs::{
    BugAnnotation, BugReporter, LocalVariableAnnotation, HIGH_PRIORITY, NORMAL_PRIORITY,
};
use crate::classfile::annotations::{
    read_annotations, read_parameter_annotations, read_type_annotations, Annotation,
};
use crate::classfile::descriptor::{argument_types, return_type};
use crate::classfile::reader::Result;
use crate::classfile::{Attribute, ClassFile, Member, MemberRef};
use crate::nullness::Element;

const METHOD_RETURN: u8 = 0x14;
const METHOD_FORMAL_PARAMETER: u8 = 0x16;

/// `NullnessAnnotation.Parser`, which only looks at the name of the annotation.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Named {
    Unknown,
    NonNull,
    CheckForNull,
    Nullable,
}

/// What the annotations of a method say that could contradict an overridden method.
struct Declared {
    may_return_null: bool,
    parameters: BTreeMap<usize, Named>,
}

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    for method in class.class.methods.iter().filter(|m| m.access & ACC_STATIC == 0) {
        let declared = Declared::on(class.class, method)?;
        if !declared.may_return_null && declared.parameters.is_empty() {
            continue;
        }
        for supertype in Supertypes::of(class.class, &class.shared.classes) {
            if overridden(class, method, &supertype).any(|m| declared.check(class, method, &m, bugs))
            {
                break;
            }
        }
    }
    Ok(())
}

impl Named {
    /// `class` is slashed.
    fn of_class(class: &str) -> Option<Self> {
        const CHECK_FOR_NULL: [&str; 10] = [
            "android/support/annotation/Nullable",
            "androidx/annotation/Nullable",
            "com/google/common/base/Nullable",
            "jakarta/annotation/Nullable",
            "org/apache/avro/reflect/Nullable",
            "org/eclipse/jdt/annotation/Nullable",
            "org/jetbrains/annotations/Nullable",
            "org/checkerframework/checker/nullness/qual/Nullable",
            "org/checkerframework/checker/nullness/compatqual/NullableDecl",
            "org/jspecify/annotations/Nullable",
        ];
        let ends = |names: &[&str]| names.iter().any(|name| class.ends_with(name));
        if ends(&["UnknownNullness"]) || class == "org/jspecify/annotations/NullUnmarked" {
            Some(Self::Unknown)
        } else if ends(&["Nonnull", "NonNull"])
            || class == "org/jetbrains/annotations/NotNull"
            || class == "org/jspecify/annotations/NullMarked"
        {
            Some(Self::NonNull)
        } else if CHECK_FOR_NULL.contains(&class) || ends(&["PossiblyNull", "CheckForNull"]) {
            Some(Self::CheckForNull)
        } else {
            ends(&["Nullable"]).then_some(Self::Nullable)
        }
    }

    fn of(annotation: &Annotation) -> Option<Self> {
        let descriptor = &annotation.descriptor;
        Self::of_class(descriptor.get(1..descriptor.len().checked_sub(1)?)?)
    }
}

impl Declared {
    fn on(class: &ClassFile, method: &Member) -> Result<Self> {
        let mut this = Self { may_return_null: false, parameters: BTreeMap::new() };
        let raw = |kind| {
            let attributes = ["RuntimeVisible", "RuntimeInvisible"].map(|prefix| {
                method.attributes.iter().find_map(|attribute| match attribute {
                    Attribute::Other { name, data } if name.strip_prefix(prefix) == Some(kind) => {
                        Some(data.as_slice())
                    }
                    _ => None,
                })
            });
            attributes.into_iter().flatten()
        };
        for data in raw("Annotations") {
            for annotation in read_annotations(data, &class.constants)? {
                this.add_returned(&annotation);
            }
        }
        for data in raw("ParameterAnnotations") {
            let parameters = read_parameter_annotations(data, &class.constants)?;
            for (index, annotations) in parameters.iter().enumerate() {
                annotations.iter().for_each(|annotation| this.add_parameter(index, annotation));
            }
        }
        for data in raw("TypeAnnotations") {
            for found in read_type_annotations(data, &class.constants)? {
                match found.sort {
                    METHOD_RETURN => this.add_returned(&found.annotation),
                    METHOD_FORMAL_PARAMETER => {
                        this.add_parameter(found.parameter.into(), &found.annotation);
                    }
                    _ => {}
                }
            }
        }
        Ok(this)
    }

    fn add_returned(&mut self, annotation: &Annotation) {
        let named = Named::of(annotation);
        self.may_return_null |= matches!(named, Some(Named::CheckForNull | Named::Nullable));
    }

    fn add_parameter(&mut self, index: usize, annotation: &Annotation) {
        if let Some(named) = Named::of(annotation).filter(|named| *named != Named::CheckForNull) {
            self.parameters.insert(index, named);
        }
    }

    /// Whether the overridden method has a contradicting annotation.
    fn check(
        &self,
        class: &ClassContext,
        method: &Member,
        overridden: &MemberId,
        bugs: &mut BugReporter,
    ) -> bool {
        let nullness = class.shared.knowledge().nullness();
        let has = |element: Element, wanted: Named| {
            let classes = nullness.annotation_classes(&element);
            classes.iter().any(|class| Named::of_class(class) == Some(wanted))
        };
        let mut found_any = false;
        if self.may_return_null && has(Element::Method(overridden.clone()), Named::NonNull) {
            let kind = "NP_METHOD_RETURN_RELAXING_ANNOTATION";
            bugs.report(class.bug_in_method(kind, HIGH_PRIORITY, method));
            found_any = true;
        }
        for (index, named) in &self.parameters {
            if has(Element::Parameter(overridden.clone(), *index), Named::CheckForNull) {
                let is_nonnull = *named == Named::NonNull;
                let priority = if is_nonnull { HIGH_PRIORITY } else { NORMAL_PRIORITY };
                let kind = "NP_METHOD_PARAMETER_TIGHTENS_ANNOTATION";
                let mut bug = class.bug_in_method(kind, priority, method);
                bug.annotations.push(parameter(method, *index));
                bugs.report(bug);
                found_any = true;
            }
        }
        found_any
    }
}

/// The original takes the index of the parameter for that of the variable.
fn parameter(method: &Member, index: usize) -> BugAnnotation {
    let variables = method.code().and_then(|code| code.local_variables()).unwrap_or_default();
    let named = variables.iter().find(|variable| usize::from(variable.index) == index + 1);
    let name = named.map(|variable| variable.name.as_str());
    let role = match name {
        Some(_) => LocalVariableAnnotation::PARAMETER_NAMED_ROLE,
        None => LocalVariableAnnotation::PARAMETER_ROLE,
    };
    let variable = LocalVariableAnnotation::new(name, index as i32 + 1, 0);
    BugAnnotation::LocalVariable(LocalVariableAnnotation { role, ..variable })
}

/// The method with the same signature, or else all of the same name that could be meant.
fn overridden<'c>(
    class: &'c ClassContext,
    method: &'c Member,
    supertype: &'c Rc<ClassFile>,
) -> impl Iterator<Item = MemberId> + 'c {
    let Member { name, descriptor, .. } = method;
    let wanted = MemberRef { class: &supertype.name, name, descriptor };
    let same = class.shared.classes.find_declared_method(wanted, false).map(|found| found.id);
    let similar = supertype.methods.iter().filter(move |candidate| {
        candidate.name == method.name
            && is_compatible(&method.descriptor, &candidate.descriptor, &class.shared.classes)
    });
    let similar = similar.take(if same.is_some() { 0 } else { usize::MAX }).map(|candidate| {
        let Member { name, descriptor, access, .. } = candidate;
        let id = MemberRef { class: &supertype.name, name, descriptor };
        MemberId::declared(id, access & ACC_STATIC != 0)
    });
    same.into_iter().chain(similar)
}

/// `compatibleParameters`
fn is_compatible(descriptor: &str, overridden: &str, classes: &Classes) -> bool {
    let is_related = |a: &str, b: &str| {
        let class = |descriptor: &str| Some(descriptor.strip_prefix('L')?.strip_suffix(';')?.to_owned());
        a == b || class(a).zip(class(b)).is_some_and(|(a, b)| classes.is_subtype(&a, &b))
    };
    argument_types(descriptor).count() == argument_types(overridden).count()
        && argument_types(descriptor).zip(argument_types(overridden)).all(|(a, b)| is_related(a, b))
        && is_related(return_type(descriptor), return_type(overridden))
}

/// `HierarchyIterator`, which skips the interfaces of the direct superclass.
struct Supertypes<'c> {
    classes: &'c Classes<'c>,
    superclass: Option<Rc<ClassFile>>,
    interfaces: VecDeque<String>,
    visited: HashSet<String>,
}

impl<'c> Supertypes<'c> {
    fn of(class: &ClassFile, classes: &'c Classes<'c>) -> Self {
        Self {
            classes,
            superclass: superclass(class, classes),
            interfaces: class.interfaces.iter().cloned().collect(),
            visited: HashSet::new(),
        }
    }
}

impl Iterator for Supertypes<'_> {
    type Item = Rc<ClassFile>;

    fn next(&mut self) -> Option<Rc<ClassFile>> {
        while let Some(name) = self.interfaces.pop_front() {
            if self.visited.insert(name.clone()) {
                let interface = self.classes.problems.check_anywhere(self.classes.get(&name));
                if let Some(interface) = interface {
                    self.interfaces.extend(interface.interfaces.iter().cloned());
                    return Some(interface);
                }
            }
        }
        let current = self.superclass.take()?;
        self.superclass = superclass(&current, self.classes);
        if let Some(next) = &self.superclass {
            self.interfaces = next.interfaces.iter().cloned().collect();
        }
        Some(current)
    }
}

fn superclass(class: &ClassFile, classes: &Classes) -> Option<Rc<ClassFile>> {
    classes.problems.check_anywhere(classes.superclass(class)).flatten()
}
