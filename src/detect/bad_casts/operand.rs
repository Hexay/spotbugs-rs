//! What is known about the value that is cast or tested.

use std::rc::Rc;

use crate::analysis::MissingClass;
use crate::bugs::BugAnnotation;
use crate::classfile::ClassFile;
use crate::detect::context::{Shared, ACC_FINAL, ACC_INTERFACE};
use crate::detect::deep_subtypes::DeepSubtypes;
use crate::types::Type;

/// What the types tell if they are not both classes.
pub enum Verdict {
    Impossible,
    Unknown,
}

/// The slashed names of the classes, or those of the elements of arrays.
pub fn class_names(operand: &Type, target: &Type) -> Result<(String, String), Verdict> {
    let (operand, target) = (operand.descriptor(), target.descriptor());
    let is_array = |descriptor: &str| descriptor.starts_with('[');
    let (mut operand, mut target) = (&*operand, &*target);
    while is_array(operand) && is_array(target) {
        (operand, target) = (&operand[1..], &target[1..]);
    }
    let holds_arrays = |descriptor: &str| {
        ["Ljava/io/Serializable;", "Ljava/lang/Object;", "Ljava/lang/Cloneable;"]
            .contains(&descriptor)
    };
    let name = |descriptor: &str| {
        Some(descriptor.strip_prefix('L')?.trim_end_matches(';').to_owned())
    };
    match (name(operand), name(target)) {
        (Some(operand), Some(target)) => Ok((operand, target)),
        _ if is_array(target) && holds_arrays(operand) => Err(Verdict::Unknown),
        _ if is_array(operand) && holds_arrays(target) => Err(Verdict::Unknown),
        _ => Err(Verdict::Impossible),
    }
}

pub struct Relation {
    pub operand: Rc<ClassFile>,
    pub target: Rc<ClassFile>,
    pub is_upcast: bool,
    pub is_downcast: bool,
    /// How likely it is that the cast works.
    pub likelihood: f64,
}

impl Relation {
    /// For slashed names.
    pub fn of(
        shared: &Shared,
        operand: &str,
        target: &str,
        is_exact: bool,
        is_same: bool,
    ) -> Result<Self, MissingClass> {
        let classes = &shared.classes;
        let (target, operand) = (classes.java_class(target)?, classes.java_class(operand)?);
        let is_upcast = classes.is_instance(&operand.name, &target.name)?;
        if is_upcast || is_same {
            return Ok(Self { operand, target, is_upcast, is_downcast: false, likelihood: 1.0 });
        }
        let is_downcast = classes.is_instance(&target.name, &operand.name)?;
        let mut relation = Self { operand, target, is_upcast, is_downcast, likelihood: 0.0 };
        if !is_exact {
            let likelihood =
                DeepSubtypes::new(shared).is_instance(&relation.operand, &relation.target.name)?;
            let limit = if relation.is_to_concrete_collection() {
                0.6
            } else if relation.is_to_abstract_collection() {
                0.3
            } else {
                1.0
            };
            relation.likelihood =
                if likelihood > limit { (likelihood + limit) / 2.0 } else { likelihood };
        }
        Ok(relation)
    }

    /// Whether no other class can be a subtype of both.
    pub fn is_complete(&self) -> bool {
        let has = |flag: u16| self.operand.access & flag != 0 || self.target.access & flag != 0;
        !has(ACC_INTERFACE) || has(ACC_FINAL)
    }

    pub fn is_to_concrete_collection(&self) -> bool {
        is_one_of(&self.target, &CONCRETE) && is_one_of(&self.operand, &ABSTRACT)
    }

    pub fn is_to_abstract_collection(&self) -> bool {
        is_one_of(&self.target, &ABSTRACT) && self.is_from_very_abstract_collection()
    }

    pub fn is_from_very_abstract_collection(&self) -> bool {
        // The original looks for `Iterable` in the wrong package.
        is_one_of(&self.operand, &["Collection", "Iterable"])
    }
}

const ABSTRACT: [&str; 6] = ["Collection", "List", "Set", "SortedSet", "SortedMap", "Map"];
const CONCRETE: [&str; 10] = [
    "LinkedHashMap",
    "LinkedHashSet",
    "HashMap",
    "HashSet",
    "TreeMap",
    "TreeSet",
    "ArrayList",
    "LinkedList",
    "Hashtable",
    "Vector",
];

/// `names` are those of classes in `java.util`.
fn is_one_of(class: &ClassFile, names: &[&str]) -> bool {
    class.name.strip_prefix("java/util/").is_some_and(|name| names.contains(&name))
}

/// The classes that values were tested for; `None` if there are several for one value.
#[derive(Default)]
pub struct InstanceChecks(Vec<(BugAnnotation, Option<String>)>);

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Check {
    None,
    Other,
    Same,
    Several,
}

impl InstanceChecks {
    pub fn add(&mut self, value: &BugAnnotation, class: &str) {
        match self.0.iter_mut().find(|(known, _)| known.is_equal(value)) {
            Some((_, known)) if known.as_deref() == Some(class) => {}
            Some((_, known)) => *known = None,
            None => self.0.push((value.clone(), Some(class.to_owned()))),
        }
    }

    pub fn of(&self, value: &BugAnnotation, class: &str) -> Check {
        match self.0.iter().find(|(known, _)| known.is_equal(value)) {
            None => Check::None,
            Some((_, None)) => Check::Several,
            Some((_, Some(known))) if known == class => Check::Same,
            Some(_) => Check::Other,
        }
    }
}
