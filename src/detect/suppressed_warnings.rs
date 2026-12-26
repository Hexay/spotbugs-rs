//! Port of `NoteSuppressedWarnings`: collects `@SuppressFBWarnings` and look-alikes.

use std::collections::{HashMap, HashSet};

use fancy_regex::Regex;

use super::context::{dotted_type, ClassContext, ACC_STATIC};
use super::lambdas::lambdas_owned_by;
use crate::bugs::{parameter_types, BugReporter, MatchType, Suppressions, Suppressor, Target};
use crate::classfile::annotations::{read_parameter_annotations, Annotation, ElementValue};
use crate::classfile::reader::Result;
use crate::classfile::{Attribute, Member};

/// Class files before Java 5 cannot have annotations.
const JAVA_5: u16 = 49;

/// Writes to the suppressions that the bug reporter already uses.
struct SuppressionCollector<'a> {
    suppressions: &'a mut Suppressions,
}

/// Suppressions on a record component end up on its field, accessor and constructor parameter.
#[derive(Default)]
struct RecordComponents(Vec<RecordComponent>);

struct RecordComponent {
    name: String,
    descriptor: String,
    field: Option<usize>,
    accessor: Option<usize>,
    parameter: Option<usize>,
}

/// `packages` are those whose `package-info` was visited, or does not exist.
pub fn visit(
    packages: &mut HashSet<String>,
    class: &ClassContext,
    bugs: &mut BugReporter,
) -> Result<()> {
    if class.class.major < JAVA_5 {
        return Ok(());
    }
    let mut collector = SuppressionCollector { suppressions: &mut bugs.suppressions };
    let package = package_of(&class.class_name);
    let is_new = packages.insert(package.to_owned());
    if class.class_name.ends_with(".package-info") {
        if is_new {
            collector.visit_package(class);
        }
        return Ok(());
    }
    if is_new {
        let info = format!("{}/package-info", package.replace('.', "/"));
        if let Ok(info) = class.shared.classes.java_class(&info) {
            collector.visit_package(&ClassContext::new(&info, class.shared));
        }
    }
    collector.visit_class(class);
    Ok(())
}

impl SuppressionCollector<'_> {
    fn visit_package(&mut self, info: &ClassContext) {
        for (pattern, match_type) in suppressed(info, &info.class.attributes) {
            let package = package_of(&info.class_name).to_owned();
            self.suppressions.add_package(package, pattern, match_type);
        }
    }

    fn visit_class(&mut self, class: &ClassContext) {
        let is_record = class.class.superclass.as_deref() == Some("java/lang/Record");
        let mut components = RecordComponents::default();
        for field in &class.class.fields {
            let id = self.visit_field(class, field);
            if is_record {
                components.0.push(RecordComponent {
                    name: field.name.clone(),
                    descriptor: field.descriptor.clone(),
                    field: id,
                    accessor: None,
                    parameter: None,
                });
            }
        }
        for method in &class.class.methods {
            self.visit_method(class, method, &mut components);
        }
        for (pattern, match_type) in suppressed(class, &class.class.attributes) {
            self.add(class, pattern, match_type, Target::Class, true);
        }
        for component in components.0 {
            let ids = [component.parameter, component.accessor, component.field];
            let ids: Vec<usize> = ids.into_iter().flatten().collect();
            if ids.len() > 1 {
                self.suppressions.link(&ids);
            }
        }
    }

    /// Returns the last suppression, the one that a record component keeps.
    fn visit_field(&mut self, class: &ClassContext, field: &Member) -> Option<usize> {
        let mut last = None;
        for (pattern, match_type) in suppressed(class, &field.attributes) {
            let target = Target::Field(class.field_annotation(field));
            let reportable = class.is_user_generated_field(field);
            last = Some(self.add(class, pattern, match_type, target, reportable));
        }
        last
    }

    fn visit_method(
        &mut self,
        class: &ClassContext,
        method: &Member,
        components: &mut RecordComponents,
    ) {
        let is_constructor = method.name == "<init>";
        let is_canonical = is_constructor && components.are_parameters_of(method);
        for attribute in &method.attributes {
            for (pattern, match_type) in suppressed(class, std::slice::from_ref(attribute)) {
                let lambdas = lambdas_owned_by(class.class, method);
                let target = Target::Method(class.method_annotation(method), lambdas);
                let reportable = class.is_user_generated_method(method);
                let id = self.add(class, pattern, match_type, target, reportable);
                if let Some(c) = components.0.iter_mut().find(|c| c.name == method.name) {
                    c.accessor = Some(id);
                }
            }
            // Constructor parameters are numbered without `this`, as in the original.
            let first = i32::from(method.access & ACC_STATIC == 0 && !is_constructor);
            for (index, annotation) in parameter_annotations(class, method, attribute) {
                for (pattern, match_type) in suppressed_by(&annotation) {
                    let register = first + index as i32;
                    let target = Target::Parameter(class.method_annotation(method), register);
                    let id = self.add(class, pattern, match_type, target, true);
                    if let Some(c) = components.0.get_mut(index).filter(|_| is_canonical) {
                        c.parameter = Some(id);
                    }
                }
            }
        }
    }

    fn add(
        &mut self,
        class: &ClassContext,
        pattern: Option<String>,
        match_type: MatchType,
        target: Target,
        is_reportable: bool,
    ) -> usize {
        self.suppressions.add(Suppressor {
            pattern,
            match_type,
            class: class.annotation(),
            target,
            is_reportable: is_reportable && class.is_user_generated(),
        })
    }
}

impl RecordComponents {
    fn are_parameters_of(&self, constructor: &Member) -> bool {
        let descriptors: String = self.0.iter().map(|c| c.descriptor.as_str()).collect();
        !self.0.is_empty() && constructor.descriptor == format!("({descriptors})V")
    }
}

/// Every parameter annotation with its parameter index. Compilers may leave out leading
/// synthetic parameters, which shifts the index by one.
fn parameter_annotations(
    class: &ClassContext,
    method: &Member,
    attribute: &Attribute,
) -> Vec<(usize, Annotation)> {
    let data = match attribute {
        Attribute::Other { name, data }
            if name == "RuntimeVisibleParameterAnnotations"
                || name == "RuntimeInvisibleParameterAnnotations" =>
        {
            data
        }
        _ => return Vec::new(),
    };
    let parameters = read_parameter_annotations(data, &class.class.constants).unwrap_or_default();
    let shift = usize::from(parameter_types(&method.descriptor).len() > parameters.len());
    let numbered = parameters.into_iter().enumerate();
    numbered.flat_map(|(i, all)| all.into_iter().map(move |a| (i + shift, a))).collect()
}

fn suppressed(class: &ClassContext, attributes: &[Attribute]) -> Vec<(Option<String>, MatchType)> {
    let annotations = class.java_annotations(attributes);
    annotations.iter().flat_map(suppressed_by).collect()
}

/// The patterns that an annotation suppresses; `None` stands for all bugs.
fn suppressed_by(annotation: &Annotation) -> Vec<(Option<String>, MatchType)> {
    let name = dotted_type(annotation);
    if !name.ends_with("SuppressWarnings") && !name.ends_with("SuppressFBWarnings") {
        return Vec::new();
    }
    // Later duplicates win, as in the original's map.
    let elements: HashMap<&str, &ElementValue> =
        annotation.elements.iter().map(|(name, value)| (name.as_str(), value)).collect();
    let match_type = match elements.get("matchType") {
        Some(ElementValue::Enum { name, .. }) => name.as_str(),
        _ => "DEFAULT",
    };
    let values = elements.get("value").copied().and_then(string_array).unwrap_or_default();
    if values.is_empty() {
        return vec![(None, MatchType::Default)];
    }
    let convert = |value: String| {
        let match_type = match match_type {
            "EXACT" => MatchType::Exact,
            "REGEX" => match Regex::new(&format!("^(?:{value})$")) {
                Ok(regex) => MatchType::Regex(regex),
                Err(_) => MatchType::Exact,
            },
            _ => MatchType::Default,
        };
        (Some(value), match_type)
    };
    values.into_iter().map(convert).collect()
}

/// `None` unless the value is an array of strings only.
fn string_array(value: &ElementValue) -> Option<Vec<String>> {
    let ElementValue::Array(values) = value else { return None };
    values.iter().map(|value| value.as_str().map(str::to_owned)).collect()
}

fn package_of(class_name: &str) -> &str {
    class_name.rsplit_once('.').map_or("", |(package, _)| package)
}
