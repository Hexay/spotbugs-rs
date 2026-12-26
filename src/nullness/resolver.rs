//! Port of `TypeQualifierResolver`: what annotations stand for, given the annotations that their
//! own classes have.

use std::rc::Rc;

use super::annotated::{class_of, declared_on, Annotations};
use crate::analysis::Classes;
use crate::classfile::annotations::{Annotation, ElementValue};
use crate::classfile::ClassFile;

pub const NONNULL: &str = "javax/annotation/Nonnull";
pub const CHECK_FOR_NULL: &str = "javax/annotation/CheckForNull";
pub const NULLABLE: &str = "javax/annotation/Nullable";
pub const ECLIPSE_DEFAULT: &str = "org/eclipse/jdt/annotation/NonNullByDefault";

const TYPE_QUALIFIER: &str = "javax/annotation/meta/TypeQualifier";
const NICKNAME: &str = "javax/annotation/meta/TypeQualifierNickname";
const DEFAULT: &str = "javax/annotation/meta/TypeQualifierDefault";
const ELEMENT_TYPE: &str = "Ljava/lang/annotation/ElementType;";

const NON_NULL_CLASSES: [&str; 13] = [
    "edu/umd/cs/findbugs/annotations/NonNull",
    "android/support/annotation/NonNull",
    "androidx/annotation/NonNull",
    "jakarta/annotation/Nonnull",
    "org/jetbrains/annotations/NotNull",
    "org/eclipse/jdt/annotation/NonNull",
    ECLIPSE_DEFAULT,
    "org/checkerframework/checker/nullness/qual/NonNull",
    "org/checkerframework/checker/nullness/compatqual/NonNullDecl",
    "org/netbeans/api/annotations/common/NonNull",
    "lombok/NonNull",
    "org/jspecify/annotations/NonNull",
    "org/jspecify/annotations/NullMarked",
];

const NULLABLE_CLASSES: [&str; 11] = [
    "android/support/annotation/Nullable",
    "androidx/annotation/Nullable",
    "com/google/common/base/Nullable",
    "jakarta/annotation/Nullable",
    "org/apache/avro/reflect/Nullable",
    "org/jetbrains/annotations/Nullable",
    "org/eclipse/jdt/annotation/Nullable",
    "org/checkerframework/checker/nullness/qual/Nullable",
    "org/checkerframework/checker/nullness/compatqual/NullableDecl",
    "org/netbeans/api/annotations/common/NullAllowed",
    "org/jspecify/annotations/Nullable",
];

pub fn plain_annotation(class: &str) -> Annotation {
    Annotation { descriptor: format!("L{class};"), elements: Vec::new() }
}

/// The last value counts if one is given twice.
pub fn element<'a>(annotation: &'a Annotation, name: &str) -> Option<&'a ElementValue> {
    annotation.elements.iter().rev().find(|(known, _)| known == name).map(|(_, value)| value)
}

/// The type qualifiers that the annotations stand for.
pub fn resolve_all(classes: &Classes, annotations: &Annotations) -> Vec<Annotation> {
    annotations.iter().flat_map(|(_, annotation)| resolve(classes, annotation)).collect()
}

pub fn resolve(classes: &Classes, annotation: &Annotation) -> Vec<Annotation> {
    let mut found = Vec::new();
    resolve_nicknames(classes, annotation, &mut Vec::new(), &mut found);
    found
}

/// Missing annotations are reported only if they are among the well-known ones.
fn annotation_class(classes: &Classes, name: &str) -> Option<Rc<ClassFile>> {
    let class = classes.get(name);
    if class.is_err() && ["javax/annotation", "jakarta/annotation"].iter().any(|p| name.starts_with(p))
    {
        classes.problems.miss_anywhere(name);
    }
    class.ok()
}

fn resolve_nicknames(
    classes: &Classes,
    annotation: &Annotation,
    active: &mut Vec<String>,
    found: &mut Vec<Annotation>,
) {
    let name = class_of(annotation);
    if active.iter().any(|known| known == name) {
        let cycle = active.join(", ");
        return classes.problems.log(format!("Cycle found in type nicknames: [{cycle}]"));
    }
    active.push(name.to_owned());
    if NULLABLE_CLASSES.contains(&name) {
        resolve_nicknames(classes, &plain_annotation(CHECK_FOR_NULL), active, found);
    } else if NON_NULL_CLASSES.contains(&name) {
        resolve_nicknames(classes, &plain_annotation(NONNULL), active, found);
    } else if let Some(class) = annotation_class(classes, name) {
        let own = declared_on(&class, &class.attributes);
        if own.keys().any(|name| name == NICKNAME) {
            for (_, meaning) in own.iter().filter(|(name, _)| *name != NICKNAME) {
                resolve_nicknames(classes, meaning, active, found);
            }
        } else if own.keys().any(|name| name == TYPE_QUALIFIER) {
            found.push(annotation.clone());
        }
    }
    active.pop();
}

/// The type qualifiers that the annotations of a class, package or method give to the elements in
/// it. `element_type` is the name of an `ElementType`.
pub fn resolve_defaults(
    classes: &Classes,
    annotations: &Annotations,
    element_type: &str,
) -> Vec<Annotation> {
    let mut found = Vec::new();
    for name in annotations.keys() {
        let Some(class) = annotation_class(classes, name) else { continue };
        let own = declared_on(&class, &class.attributes);
        let default = own.iter().find(|(name, _)| *name == DEFAULT);
        let Some(ElementValue::Array(targets)) = default.and_then(|(_, a)| element(a, "value"))
        else {
            continue;
        };
        let applies = targets.iter().any(|target| {
            matches!(target, ElementValue::Enum { descriptor, name }
                if descriptor == ELEMENT_TYPE && name == element_type)
        });
        if applies {
            for (_, meaning) in own.iter().filter(|(name, _)| *name != DEFAULT) {
                found.extend(resolve(classes, meaning));
            }
        }
    }
    found
}
