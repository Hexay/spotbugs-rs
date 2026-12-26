//! Comparisons with `==`: `checkRefComparison`.

use std::rc::Rc;

use super::{Comparison, Search};
use crate::bugs::{
    BugAnnotation, FieldAnnotation, TypeAnnotation, WarningProperties, EXP_PRIORITY,
    HIGH_PRIORITY, NORMAL_PRIORITY,
};
use crate::cfg::Location;
use crate::classfile::ClassFile;
use crate::dataflow::{Result, WRAPPERS};
use crate::detect::context::{ACC_ENUM, ACC_FINAL, ACC_PROTECTED, ACC_PUBLIC, ACC_STATIC};
use crate::detect::equality::{self, Compatibility};
use crate::types::{Origin, Type, OBJECT};

const STRING: &str = "java.lang.String";

/// `Type.getClassName`, which is defined for all types.
fn class_name(kind: &Type) -> String {
    kind.class_name().map_or_else(|| kind.to_java_string(), |name| name.to_string())
}

impl Search<'_, '_> {
    /// `is_assertion` for `assertSame`.
    pub(super) fn check_identity(&mut self, at: Location, is_assertion: bool) -> Result<()> {
        let operands = self.operands(at)?;
        let [left, right] = &operands;
        if matches!(left, Type::Null) || matches!(right, Type::Null) {
            return Ok(());
        }
        let names = [class_name(left), class_name(right)];
        let classes = [self.find_class(&names[0]), self.find_class(&names[1])];
        let are_same_enum = matches!(&classes, [Some(a), Some(b)]
            if a.name == b.name && a.access & ACC_ENUM != 0);
        let is_reference = operands.iter().all(Type::is_reference);
        if are_same_enum
            || names.iter().all(|name| name == "java.lang.Class")
            || self.is_inside_equals(&names)
            || !is_reference
        {
            return Ok(());
        }
        let shared = self.method.class.shared;
        let found = equality::Comparison { shared, is_identity: true }.of(left, right);
        if !matches!(found, Compatibility::SeemsOk | Compatibility::Unchecked) {
            if !is_assertion {
                let kind = "EC_UNRELATED_TYPES_USING_POINTER_EQUALITY";
                let bug = self.mismatch(kind, found.priority(), at, &operands);
                self.accumulate(bug, at);
            }
            return Ok(());
        }
        if operands.iter().all(|kind| kind.java_equals(&Type::object())) {
            return Ok(());
        }
        let is_string = |kind: &Type| kind.class_name().is_some_and(|name| &**name == STRING);
        if operands.iter().any(is_string) {
            self.add_strings(at, &operands);
            return Ok(());
        }
        let wrapper = names.iter().find(|name| WRAPPERS.contains(&name.as_str()));
        self.add_objects(at, &operands, wrapper.map(String::as_str));
        Ok(())
    }

    /// Also for primitive types, whose names are then reported as missing.
    fn find_class(&self, dotted: &str) -> Option<Rc<ClassFile>> {
        if dotted.ends_with("[]") {
            return None;
        }
        let classes = &self.method.class.shared.classes;
        classes.problems.check(classes.java_class(&dotted.replace('.', "/")))
    }

    /// `isComparisonInsideEqualsMethod`
    fn is_inside_equals(&self, names: &[String; 2]) -> bool {
        let class = self.method.class.class.name.replace('/', ".");
        self.method.method.name == "equals"
            && names.iter().any(|name| *name == class)
            && names.iter().all(|name| *name == class || name == OBJECT)
    }

    fn add_strings(&mut self, at: Location, operands: &[Type; 2]) {
        let has = |origin| operands.iter().any(|kind| kind.origin() == Some(origin));
        let access = self.method.method.access;
        let mut kind = "ES_COMPARING_STRINGS_WITH_EQ";
        let property = if operands.iter().all(Type::is_static_string) {
            Some(super::COMPARE_STATIC_STRINGS)
        } else if has(Origin::DynamicString) {
            Some(super::DYNAMIC_AND_UNKNOWN)
        } else if has(Origin::ParameterString) {
            kind = "ES_COMPARING_PARAMETER_STRING_WITH_EQ";
            let is_visible = access & (ACC_PUBLIC | ACC_PROTECTED) != 0;
            Some(if is_visible {
                super::STRING_PARAMETER_IN_PUBLIC_METHOD
            } else {
                super::STRING_PARAMETER
            })
        } else if has(Origin::EmptyString) {
            Some(super::EMPTY_AND_UNKNOWN)
        } else if has(Origin::StaticString) {
            Some(super::STATIC_AND_UNKNOWN)
        } else {
            self.types.analysis.saw_intern().then_some(super::SAW_INTERN)
        };
        let mut properties = WarningProperties::default();
        property.into_iter().for_each(|property| properties.add(property));
        let sources = self.sources(at);
        let string = Type::of_class(STRING);
        let comparison = self.comparison(kind, NORMAL_PRIORITY, at, &string, sources, properties);
        self.strings.push(comparison);
    }

    /// `handleSuspiciousRefComparison`; `wrapper` is the class of one that is a wrapper object.
    fn add_objects(&mut self, at: Location, operands: &[Type; 2], wrapper: Option<&str>) {
        let field = operands.iter().find_map(|kind| self.types.analysis.constant_field(kind));
        let mut kind = "RC_REF_COMPARISON";
        let mut priority = if wrapper.is_some() { HIGH_PRIORITY } else { EXP_PRIORITY };
        let constant = field.as_ref().filter(|field| {
            field.access & ACC_STATIC != 0 && field.access & ACC_FINAL != 0
        });
        if wrapper == Some("java.lang.Boolean") {
            kind = "RC_REF_COMPARISON_BAD_PRACTICE_BOOLEAN";
            priority = NORMAL_PRIORITY;
        } else if let Some(field) = constant {
            kind = "RC_REF_COMPARISON_BAD_PRACTICE";
            if field.access & ACC_PUBLIC != 0 || self.method.method.access & ACC_PUBLIC == 0 {
                priority = NORMAL_PRIORITY;
            }
        }
        let sources = match &field {
            Some(field) => {
                let role = FieldAnnotation::LOADED_FROM_ROLE;
                let found = self.method.class.referenced_field((*field.id).as_ref(), field.id.is_static);
                vec![BugAnnotation::Field(FieldAnnotation { role, ..found })]
            }
            None => self.sources(at),
        };
        let found = Type::from_descriptor(&operands[0].descriptor());
        let properties = WarningProperties::default();
        let comparison = self.comparison(kind, priority, at, &found, sources, properties);
        self.others.push(comparison);
    }

    fn comparison(
        &self,
        kind: &str,
        priority: i32,
        at: Location,
        found: &Type,
        sources: Vec<BugAnnotation>,
        properties: WarningProperties,
    ) -> Comparison {
        let mut bug = self.method.method_gen_bug(kind, priority, &self.analyses.cfg);
        let found = self.method.class.described_type(found, TypeAnnotation::FOUND_ROLE);
        bug.annotations.push(found);
        bug.annotations.extend(sources);
        let pc = self.analyses.cfg.code.position(at.handle);
        Comparison { bug, line: self.line(at), at, pc, properties }
    }
}
