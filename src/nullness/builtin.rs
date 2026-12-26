//! Port of `DefaultNullnessAnnotations`, and the databases about methods of the JDK.
//! `tools/extract-nullness.py` makes the list of annotations.

use std::collections::HashMap;

use super::annotated::{insert, Annotations};
use super::resolver::{plain_annotation, CHECK_FOR_NULL, NONNULL, NULLABLE};
use crate::analysis::{read_properties, Classes, MemberId, Members};
use crate::classfile::annotations::{Annotation, ElementValue};
use crate::classfile::MemberRef;

const DEFAULTS: &str = include_str!("../../resources/default_nullness.txt");
const NONNULL_RETURNS: &str = include_str!("../../resources/jdkBaseNonnullReturn.db");
const DEREFERENCED: &str = include_str!("../../resources/jdkBaseUnconditionalDeref.db");

/// Annotations that are not in the class files.
#[derive(Default)]
pub struct Added {
    pub classes: HashMap<String, Vec<Annotation>>,
    pub fields: HashMap<MemberId, Vec<Annotation>>,
    pub methods: HashMap<MemberId, Vec<Annotation>>,
    pub parameters: HashMap<(MemberId, usize), Vec<Annotation>>,
}

impl Added {
    /// Looks up members in the order of the original, because `Members` remembers failures.
    pub fn load(classes: &Classes, members: &Members) -> Self {
        let mut added = Self::default();
        for line in DEFAULTS.lines() {
            let parts: Vec<&str> = line.split(' ').collect();
            added.add(&parts, classes, members).expect("the list was generated");
        }
        added
    }

    fn add(&mut self, parts: &[&str], classes: &Classes, members: &Members) -> Option<()> {
        let kind = *parts.last()?;
        if let ["Default", target, class, _] = parts {
            let class = class.replace('.', "/");
            if classes.get(&class).is_ok() || class.ends_with("package-info") {
                self.classes.entry(class).or_default().push(default_annotation(target, kind)?);
            }
            return Some(());
        }
        let [_, class, name, descriptor, is_static, ..] = parts else { return None };
        let class = class.replace('.', "/");
        let member = MemberRef { class: &class, name, descriptor };
        let is_static = *is_static == "true";
        let annotation = plain_annotation(class_for(kind)?);
        if parts[0] == "Field" {
            let field = members.field(classes, member, is_static);
            if field.is_resolved {
                self.fields.entry((*field).clone()).or_default().push(annotation);
            }
            return Some(());
        }
        if classes.get(&class).is_err() {
            return Some(());
        }
        let method = match classes.find_declared_method(member, is_static) {
            Some(found) => found.id,
            None => (*members.method(classes, member, is_static)).clone(),
        };
        if parts[0] == "Method" {
            self.methods.entry(method).or_default().push(annotation);
        } else if method.class == class {
            let parameter = parts.get(5)?.parse().ok()?;
            self.parameters.entry((method, parameter)).or_default().push(annotation);
        }
        Some(())
    }
}

/// Adds annotations to those from a class file.
pub fn extend(annotations: &mut Annotations, added: Option<&Vec<Annotation>>) {
    added.into_iter().flatten().for_each(|annotation| insert(annotations, annotation.clone()));
}

fn class_for(kind: &str) -> Option<&'static str> {
    Some(match kind {
        "CHECK_FOR_NULL" => CHECK_FOR_NULL,
        "NONNULL" => NONNULL,
        "NULLABLE" | "UNKNOWN_NULLNESS" => NULLABLE,
        _ => return None,
    })
}

fn default_annotation(target: &str, kind: &str) -> Option<Annotation> {
    let class = match (target, kind) {
        ("PARAMETER", "NONNULL") => {
            return Some(plain_annotation("javax/annotation/ParametersAreNonnullByDefault"));
        }
        ("METHOD", "NONNULL") => {
            let class = "edu/umd/cs/findbugs/annotations/ReturnValuesAreNonnullByDefault";
            return Some(plain_annotation(class));
        }
        ("PARAMETER", _) => "edu/umd/cs/findbugs/annotations/DefaultAnnotationForParameters",
        _ => return None,
    };
    let value = ElementValue::Class(format!("L{};", class_for(kind)?));
    Some(Annotation { elements: vec![("value".to_owned(), value)], ..plain_annotation(class) })
}

/// Methods that are known to return null or not to.
pub fn nonnull_returns() -> HashMap<MemberId, bool> {
    read_nonnull_returns(NONNULL_RETURNS).expect("the resource is a database")
}

/// The parameters that methods always dereference, one bit for each.
pub fn dereferenced_parameters() -> HashMap<MemberId, u32> {
    read_dereferenced_parameters(DEREFERENCED).expect("the resource is a database")
}

/// `None` if the text is not a database.
pub fn read_nonnull_returns(text: &str) -> Option<HashMap<MemberId, bool>> {
    let read = |(method, value): (_, &str)| (method, value.eq_ignore_ascii_case("true"));
    read_properties(text).map(|property| property.map(read)).collect()
}

/// `None` if the text is not a database.
pub fn read_dereferenced_parameters(text: &str) -> Option<HashMap<MemberId, u32>> {
    let read = |property: Option<(_, &str)>| {
        let (method, bits) = property?;
        Some((method, bits.parse::<i32>().ok()? as u32))
    };
    read_properties(text).map(read).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_databases() {
        assert_eq!(nonnull_returns().len(), NONNULL_RETURNS.lines().count());
        assert_eq!(dereferenced_parameters().len(), DEREFERENCED.lines().count());
    }
}
