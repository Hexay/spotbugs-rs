//! Ports of `SloppyBugComparator` and of the class name rewriting that comparators can do.

use std::cmp::Ordering;
use std::collections::HashMap;

use crate::bugs::{BugInstance, FieldAnnotation, MethodAnnotation};
use crate::classfile::descriptor::{argument_types, return_type};
use crate::java::compare_strings;

/// Dotted names of classes that have moved, with their new names.
#[derive(Default)]
pub struct Renames(pub HashMap<String, String>);

impl Renames {
    pub fn class<'a>(&'a self, name: &'a str) -> &'a str {
        self.0.get(name).map_or(name, String::as_str)
    }

    /// `rewriteSignature`: arrays stay as they are.
    pub fn signature(&self, signature: &str) -> String {
        let class = signature.strip_prefix('L').and_then(|rest| rest.strip_suffix(';'));
        class.map_or_else(
            || signature.to_owned(),
            |class| format!("L{};", self.class(&class.replace('/', ".")).replace('.', "/")),
        )
    }

    pub fn method_signature(&self, signature: &str) -> String {
        if self.0.is_empty() {
            return signature.to_owned();
        }
        let parameters: String =
            argument_types(signature).map(|argument| self.signature(argument)).collect();
        format!("({parameters}){}", self.signature(return_type(signature)))
    }

    /// `compareTo` of the rewritten methods.
    pub fn compare_methods(&self, a: &MethodAnnotation, b: &MethodAnnotation) -> Ordering {
        compare_strings(self.class(&a.class_name), self.class(&b.class_name))
            .then_with(|| compare_strings(&a.name, &b.name))
            .then_with(|| {
                let (a, b) = (self.method_signature(&a.signature), self.method_signature(&b.signature));
                compare_strings(&a, &b)
            })
    }

    pub fn compare_fields(&self, a: &FieldAnnotation, b: &FieldAnnotation) -> Ordering {
        compare_strings(self.class(&a.class_name), self.class(&b.class_name))
            .then_with(|| compare_strings(&a.name, &b.name))
            .then_with(|| compare_strings(&self.signature(&a.signature), &self.signature(&b.signature)))
    }

    /// `SloppyBugComparator.compare`: the kind of problem and the place count.
    pub fn compare_sloppily(&self, a: &BugInstance, b: &BugInstance) -> Ordering {
        let class = |bug: &BugInstance| bug.primary_class().map(|c| c.class_name.clone());
        let methods = (a.primary_method(), b.primary_method());
        compare_strings(&a.pattern.abbrev, &b.pattern.abbrev)
            .then_with(|| {
                compare_options(class(a).as_ref(), class(b).as_ref(), |a, b| {
                    compare_strings(self.class(a), self.class(b))
                })
            })
            .then_with(|| compare_options(methods.0, methods.1, |a, b| self.compare_methods(a, b)))
            .then_with(|| match methods {
                (Some(_), Some(_)) => Ordering::Equal,
                _ => compare_options(a.primary_field(), b.primary_field(), |a, b| {
                    self.compare_fields(a, b)
                }),
            })
    }
}

/// `null` comes first.
pub fn compare_options<T>(
    a: Option<T>,
    b: Option<T>,
    compare: impl FnOnce(T, T) -> Ordering,
) -> Ordering {
    match (a, b) {
        (Some(a), Some(b)) => compare(a, b),
        (a, b) => a.is_some().cmp(&b.is_some()),
    }
}

#[cfg(test)]
mod tests {
    use super::Renames;

    #[test]
    fn rewrites_signatures() {
        let renames = Renames([("a.B".to_owned(), "c.D".to_owned())].into());
        assert_eq!(renames.method_signature("(I[La/B;La/B;)La/B;"), "(I[La/B;Lc/D;)Lc/D;");
    }
}
