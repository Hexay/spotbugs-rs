//! Port of `CheckReturnAnnotationDatabase`: for which methods the result of a call matters.
//! `tools/extract-check-return.py` makes the list of known methods.

mod notes;

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use super::context::is_marked_synthetic;
use crate::analysis::{Classes, MemberId, Members};
use crate::classfile::{is_synthetic, ClassFile, MemberRef};

pub use notes::{visit, Notes};

const KNOWN: &str = include_str!("../../../resources/check_return.txt");
const THROWABLE: &str = "java/lang/Throwable";
const THREAD: &str = "java/lang/Thread";

/// `CheckReturnValueAnnotation`, in the order of the original's indexes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum CheckReturn {
    High,
    Medium,
    Low,
    Ignore,
    VeryHigh,
    LowBadPractice,
    MediumBadPractice,
    /// Never declared, but found out by `FunctionsThatMightBeMistakenForProcedures`.
    Inferred,
}

pub struct CheckReturns {
    declared: Notes,
    resolved: RefCell<HashMap<Rc<MemberId>, Option<CheckReturn>>>,
}

impl CheckReturn {
    pub fn priority(self) -> i32 {
        match self {
            Self::VeryHigh => 0,
            Self::High => 1,
            Self::Medium | Self::MediumBadPractice | Self::Inferred => 2,
            Self::Low | Self::LowBadPractice => 3,
            Self::Ignore => 5,
        }
    }

    pub fn pattern(self) -> &'static str {
        match self {
            Self::LowBadPractice | Self::MediumBadPractice => "RV_RETURN_VALUE_IGNORED_BAD_PRACTICE",
            Self::Inferred => "RV_RETURN_VALUE_IGNORED_INFERRED",
            _ => "RV_RETURN_VALUE_IGNORED",
        }
    }

    fn by_name(name: &str) -> Option<Self> {
        Some(match name {
            "HIGH" => Self::High,
            "MEDIUM" => Self::Medium,
            "LOW" => Self::Low,
            "IGNORE" => Self::Ignore,
            "LOW_BAD_PRACTICE" => Self::LowBadPractice,
            "MEDIUM_BAD_PRACTICE" => Self::MediumBadPractice,
            _ => return None,
        })
    }
}

impl CheckReturns {
    /// Looks up methods in the order of the original, because `Members` remembers failures.
    pub fn new(classes: &Classes, members: &Members) -> Self {
        let mut declared = Notes::default();
        for line in KNOWN.lines() {
            let parts: Vec<&str> = line.split(' ').collect();
            let kind = CheckReturn::by_name(parts[0]).expect("the list was generated");
            match parts[1..] {
                [class, name, descriptor, is_static] => {
                    let method = MemberRef { class, name, descriptor };
                    let found = members.method(classes, method, is_static == "true");
                    if found.class == class {
                        declared.methods.insert((*found).clone(), kind);
                    }
                }
                _ => {
                    declared.classes.insert(parts[1].to_owned(), kind);
                }
            }
        }
        Self { declared, resolved: RefCell::default() }
    }

    pub fn add(&mut self, notes: Notes) {
        self.declared.methods.extend(notes.methods);
        self.declared.classes.extend(notes.classes);
        self.resolved.get_mut().clear();
    }

    /// `annotationIsDirect`
    pub fn is_direct(&self, method: &MemberId) -> bool {
        self.declared.methods.contains_key(method)
    }

    /// `getResolvedAnnotation(method, false)`. The original also looks at the annotations of a
    /// `package-info`, but compares descriptors with class names there, which never match.
    pub fn of(
        &self,
        method: &Rc<MemberId>,
        classes: &Classes,
        members: &Members,
    ) -> Option<CheckReturn> {
        let MemberId { class, name, descriptor, is_static, .. } = &**method;
        if name.starts_with("access$") {
            return None;
        }
        if name == "<init>" {
            if let Some(kind) = of_constructor(class, classes) {
                return Some(kind);
            }
        } else if name == "equals" && descriptor == "(Ljava/lang/Object;)Z" && !is_static
            || matches!(class.as_str(), "java/lang/StringBuffer" | "java/lang/StringBuilder")
                && descriptor.ends_with(")Ljava/lang/String;")
        {
            return Some(CheckReturn::Medium);
        }
        if let Some(known) = self.resolved.borrow().get(method) {
            return *known;
        }
        let kind = self.resolve(method, classes, members);
        self.resolved.borrow_mut().insert(method.clone(), kind);
        kind
    }

    /// `getUncachedResolvedAnnotation`
    fn resolve(
        &self,
        method: &MemberId,
        classes: &Classes,
        members: &Members,
    ) -> Option<CheckReturn> {
        if let Some(kind) = self.declared.methods.get(method) {
            return Some(*kind);
        }
        let class = classes.get(&method.class);
        if !method.is_static && method.name != "<init>" {
            let class: &ClassFile = &*classes.problems.check(class.clone())?;
            let inherited = class.superclass.iter().chain(&class.interfaces).filter_map(|name| {
                let overridden = MemberRef { class: name, ..method.as_ref() };
                let overridden = members.method(classes, overridden, false);
                Some(overridden).filter(|found| found.is_resolved)
            });
            let inherited = inherited.filter_map(|method| self.of(&method, classes, members));
            let inherited = inherited.max();
            if inherited.is_some() {
                return inherited;
            }
            method.find_in(&class.methods)?;
        }
        let is_hidden = class.is_ok_and(|class| {
            let declared = method.find_in(&class.methods).filter(|_| method.is_resolved);
            is_marked_synthetic(class.access, &class.attributes) || declared.is_some_and(is_synthetic)
        });
        if is_hidden {
            return None;
        }
        let package = method.class.rsplit_once('/').map_or("", |(package, _)| package);
        let separator = if package.is_empty() { "" } else { "/" };
        let defaults = &self.declared.classes;
        let of_class = defaults.get(&method.class);
        of_class.or_else(|| defaults.get(&format!("{package}{separator}package-info"))).copied()
    }
}

fn of_constructor(class: &str, classes: &Classes) -> Option<CheckReturn> {
    let is_a = |supertype| {
        classes.problems.check(classes.is_instance(class, supertype)).unwrap_or(false)
    };
    if class == THREAD || is_a(THROWABLE) {
        return Some(CheckReturn::VeryHigh);
    }
    is_a(THREAD).then_some(CheckReturn::Low)
}
