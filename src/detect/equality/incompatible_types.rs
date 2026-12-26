//! Port of `IncompatibleTypes`: whether objects of two types can be equal.

use super::EQUALS;
use crate::analysis::{MemberId, MissingClass};
use crate::bugs::{HIGH_PRIORITY, IGNORE_PRIORITY, LOW_PRIORITY, NORMAL_PRIORITY};
use crate::classfile::MemberRef;
use crate::detect::context::{Shared, ACC_FINAL, ACC_INTERFACE};
use crate::types::Type;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Compatibility {
    SeemsOk,
    ArrayAndNonArray,
    PrimitiveArrayAndOtherArray,
    IncompatiblePrimitiveArrays,
    Unchecked,
    ArrayAndObject,
    IncompatibleClasses,
    UnrelatedClassAndInterface,
    UnrelatedFinalClassAndInterface,
    UnrelatedInterfaces,
    UnrelatedInterfacesWithoutImplementations,
    UnrelatedUtilInterface,
    MatchesTypeParameter,
}

type Lookup<T> = Result<T, MissingClass>;

pub struct Comparison<'a> {
    pub shared: &'a Shared<'a>,
    /// Whether the objects are compared with `==`.
    pub is_identity: bool,
}

impl Compatibility {
    /// The priority of a bug about treating the types as compatible.
    pub fn priority(self) -> i32 {
        match self {
            Self::SeemsOk | Self::Unchecked | Self::ArrayAndObject => IGNORE_PRIORITY,
            Self::UnrelatedInterfacesWithoutImplementations => LOW_PRIORITY,
            Self::UnrelatedClassAndInterface | Self::UnrelatedInterfaces => NORMAL_PRIORITY,
            _ => HIGH_PRIORITY,
        }
    }
}

impl Comparison<'_> {
    /// `getPriorityForAssumingCompatible`
    pub fn of(&self, expected: &Type, actual: &Type) -> Compatibility {
        if expected.java_equals(actual) || !expected.is_reference() || !actual.is_reference() {
            return Compatibility::SeemsOk;
        }
        let (mut expected, mut actual) = (expected.clone(), actual.clone());
        while let (Some(a), Some(b)) = (expected.element(), actual.element()) {
            (expected, actual) = (a, b);
        }
        let is_primitive = |kind: &Type| matches!(kind, Type::Primitive(_));
        if is_primitive(&expected) != is_primitive(&actual) {
            return Compatibility::PrimitiveArrayAndOtherArray;
        }
        if is_primitive(&expected) && !expected.java_equals(&actual) {
            return Compatibility::IncompatiblePrimitiveArrays;
        }
        if matches!(expected, Type::Array(..)) {
            return with_array(&actual);
        }
        if matches!(actual, Type::Array(..)) {
            return with_array(&expected);
        }
        if expected.java_equals(&actual) || !expected.is_object() || !actual.is_object() {
            return Compatibility::SeemsOk;
        }
        let found = self.of_objects(&expected, &actual);
        self.shared.classes.problems.check(found).unwrap_or(Compatibility::SeemsOk)
    }

    fn of_objects(&self, expected: &Type, actual: &Type) -> Lookup<Compatibility> {
        if actual.java_equals(&Type::object()) {
            return Ok(Compatibility::Unchecked);
        }
        if expected.java_equals(&Type::object()) {
            return Ok(Compatibility::SeemsOk);
        }
        let classes = &self.shared.classes;
        if !classes.is_subtype_of(expected, actual)? && !classes.is_subtype_of(actual, expected)? {
            let script = Type::of_class("com.google.gwt.core.client.JavaScriptObject");
            if classes.is_subtype_of(expected, &script)? && classes.is_subtype_of(actual, &script)?
            {
                return Ok(Compatibility::SeemsOk);
            }
            let name = |kind: &Type| kind.class_name().map(|name| name.replace('.', "/"));
            let (Some(a), Some(b)) = (name(expected), name(actual)) else {
                return Ok(Compatibility::SeemsOk);
            };
            return self.of_unrelated(&a, &b);
        }
        let (Some(a), Some(b)) = (expected.parameters(), actual.parameters()) else {
            return Ok(Compatibility::SeemsOk);
        };
        let is = |name| classes.is_subtype_of(expected, &Type::of_class(name));
        if a.len() != b.len() || !is("java.util.Collection")? && !is("java.util.Map")? {
            return Ok(Compatibility::SeemsOk);
        }
        let mut of_parameters = a.iter().zip(b).map(|(a, b)| self.of(a, b));
        let first = of_parameters.find(|found| found.priority() <= NORMAL_PRIORITY);
        Ok(first.unwrap_or(Compatibility::SeemsOk))
    }

    /// For slashed names of different classes.
    pub fn of_unrelated(&self, a: &str, b: &str) -> Lookup<Compatibility> {
        if a == b {
            return Ok(Compatibility::SeemsOk);
        }
        let Shared { classes, subtypes, .. } = self.shared;
        let [a_class, b_class] = [classes.get(a)?, classes.get(b)?];
        let equals = self.inherited_equals(a)?;
        if equals == self.inherited_equals(b)? {
            if equals.class == "java/lang/Enum" {
                return Ok(Compatibility::IncompatibleClasses);
            }
            if !self.is_identity && equals.class != "java/lang/Object" {
                return Ok(Compatibility::SeemsOk);
            }
        }
        for container in ["java/util/Set", "java/util/Map", "java/util/List"] {
            if classes.is_known_subtype(a, container)? && classes.is_known_subtype(b, container)? {
                return Ok(Compatibility::SeemsOk);
            }
        }
        let has = |flag: u16| [&a_class, &b_class].map(|class| class.access & flag != 0);
        let are_interfaces = has(ACC_INTERFACE);
        if are_interfaces == [false, false] {
            return Ok(Compatibility::IncompatibleClasses);
        }
        if !subtypes.all(classes, a).is_disjoint(&subtypes.all(classes, b)) {
            return Ok(Compatibility::SeemsOk);
        }
        if are_interfaces == [true, true] {
            let is_implemented = |name| subtypes.has_subclass(classes, name);
            return Ok(if is_implemented(a) && is_implemented(b) {
                Compatibility::UnrelatedInterfaces
            } else {
                Compatibility::UnrelatedInterfacesWithoutImplementations
            });
        }
        Ok(if has(ACC_FINAL).contains(&true) {
            Compatibility::UnrelatedFinalClassAndInterface
        } else if [a, b].iter().any(|name| name.starts_with("java/util/")) {
            Compatibility::UnrelatedUtilInterface
        } else {
            Compatibility::UnrelatedClassAndInterface
        })
    }

    /// `getInvokedMethod` for `equals`
    fn inherited_equals(&self, class: &str) -> Lookup<MemberId> {
        let (name, descriptor) = EQUALS;
        let mut class = class.to_owned();
        loop {
            let equals = MemberRef { class: &class, name, descriptor };
            if let Some(found) = self.shared.classes.find_declared_method(equals, false) {
                return Ok(found.id);
            }
            let current = self.shared.classes.get(&class)?;
            class = current.superclass.clone().ok_or_else(MissingClass::unnamed)?;
        }
    }
}

fn with_array(other: &Type) -> Compatibility {
    match other.descriptor().as_str() {
        "Ljava/lang/Object;" => Compatibility::ArrayAndObject,
        "Ljava/io/Serializable;" | "Ljava/lang/Cloneable;" => Compatibility::SeemsOk,
        _ => Compatibility::ArrayAndNonArray,
    }
}
