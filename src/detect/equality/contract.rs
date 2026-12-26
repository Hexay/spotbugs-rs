//! Port of `FindHEmismatch`: classes that define only some of `equals`, `hashCode` and
//! `compareTo`, or the wrong ones.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use super::declared::Declared;
use super::hash_containers::HashedClasses;
use super::EQUALS;
use crate::analysis::FoundMethod;
use crate::bugs::{
    simple_name, BugAnnotation, BugInstance, BugReporter, MethodAnnotation, HIGH_PRIORITY,
    LOW_PRIORITY, NORMAL_PRIORITY,
};
use crate::classfile::reader::Result;
use crate::classfile::{Member, MemberRef};
use crate::detect::context::{
    ClassContext, ACC_ABSTRACT, ACC_FINAL, ACC_INTERFACE, ACC_PROTECTED, ACC_PUBLIC,
};

const OBJECT: &str = "java/lang/Object";
const ENUM: &str = "java/lang/Enum";

/// Where a class gets a method from.
enum Origin {
    /// `java.lang.Object`
    Default,
    Own,
    Inherited(FoundMethod),
}

struct Contract<'a> {
    class: &'a ClassContext<'a>,
    declared: Declared<'a>,
    equals: Origin,
    hash_code: Origin,
    is_abstract: bool,
    is_visible: bool,
    annotations: RefCell<HashMap<*const Member, MethodAnnotation>>,
}

pub fn visit(this: &mut HashedClasses, class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    let declared = Declared::in_class(class, bugs);
    this.visit(class)?;
    let access = class.class.access;
    if access & ACC_INTERFACE != 0 || class.class.name == OBJECT {
        return Ok(());
    }
    let equals =
        if declared.equals_object.is_some() { Origin::Own } else { equals_origin(class, bugs) };
    let hash_code =
        if declared.hash_code.is_some() { Origin::Own } else { hash_code_origin(class, bugs) };
    let contract = Contract {
        class,
        declared,
        equals,
        hash_code,
        is_abstract: access & ACC_ABSTRACT != 0,
        is_visible: access & (ACC_PUBLIC | ACC_PROTECTED) != 0,
        annotations: RefCell::default(),
    };
    let found = [
        contract.check_equals(),
        contract.check_comparison(),
        contract.check_uncalled_comparison(),
        contract.check_lonely_hash_code(),
        contract.check_lonely_equals(this),
        contract.check_inherited_equals(),
    ];
    found.into_iter().flatten().for_each(|bug| bugs.report(bug));
    Ok(())
}

impl Origin {
    fn is_default(&self) -> bool {
        matches!(self, Self::Default)
    }

    fn is_final(&self) -> bool {
        matches!(self, Self::Inherited(found) if found.member().access & ACC_FINAL != 0)
    }
}

impl Contract<'_> {
    fn bug(&self, kind: &str, priority: i32, method: Option<&Member>) -> BugInstance {
        let mut bug = self.class.bug(kind, priority);
        bug.annotations.extend(method.map(|method| BugAnnotation::Method(self.annotation(method))));
        bug
    }

    /// The original has one object for each method.
    fn annotation(&self, method: &Member) -> MethodAnnotation {
        let mut annotations = self.annotations.borrow_mut();
        let annotation = annotations.entry(std::ptr::from_ref(method)).or_insert_with(|| {
            let mut annotation = self.class.method_annotation(method);
            if let Some(lines) = &mut annotation.source_lines {
                lines.synthetic_mark = Some(Rc::default());
            }
            annotation
        });
        annotation.clone()
    }

    fn has_equals(&self) -> bool {
        self.declared.equals_object.is_some() || self.declared.equals_self.is_some()
    }

    /// An `equals` for something else than `Object`.
    fn check_equals(&self) -> Option<BugInstance> {
        let declared = &self.declared;
        let superclass = self.class.class.superclass.as_deref().unwrap_or(OBJECT);
        let is_default = self.equals.is_default();
        if !self.has_equals() {
            let other = declared.equals_other?;
            let kind = if is_default { "EQ_OTHER_USE_OBJECT" } else { "EQ_OTHER_NO_OBJECT" };
            let mut bug = self.bug(kind, NORMAL_PRIORITY, Some(other));
            bug.annotations.push(BugAnnotation::Class(self.class.foreign_class(superclass)));
            return Some(bug);
        }
        if declared.equals_object.is_some() {
            return None;
        }
        let (kind, priority) = if is_default {
            let is_lowered = self.hash_code.is_default() || self.is_abstract;
            let priority = HIGH_PRIORITY + i32::from(is_lowered) + i32::from(!self.is_visible);
            ("EQ_SELF_USE_OBJECT", priority)
        } else if superclass == ENUM {
            ("EQ_DONT_DEFINE_EQUALS_FOR_ENUM", HIGH_PRIORITY)
        } else {
            let priority = NORMAL_PRIORITY - i32::from(declared.has_fields);
            ("EQ_SELF_NO_OBJECT", priority + i32::from(self.is_abstract))
        };
        Some(self.bug(kind, priority, declared.equals))
    }

    fn check_comparison(&self) -> Option<BugInstance> {
        let compared = self.declared.compare_to_self.or(self.declared.compare_to_object)?;
        let priority = if self.is_abstract { LOW_PRIORITY } else { NORMAL_PRIORITY };
        let bug = || self.bug("EQ_COMPARETO_USE_OBJECT_EQUALS", priority, Some(compared));
        self.equals.is_default().then(bug)
    }

    fn check_uncalled_comparison(&self) -> Option<BugInstance> {
        let declared = &self.declared;
        let is_uncalled = declared.compare_to_object.is_none()
            && !declared.has_compare_to_bridge
            && declared.compare_to_self.is_some()
            && self.class.class.superclass.as_deref() != Some(OBJECT);
        is_uncalled.then(|| self.bug("CO_SELF_NO_OBJECT", NORMAL_PRIORITY, declared.compare_to))
    }

    fn check_lonely_hash_code(&self) -> Option<BugInstance> {
        let hash_code = self.declared.hash_code?;
        if hash_code.access & ACC_ABSTRACT != 0 || self.has_equals() || self.equals.is_final() {
            return None;
        }
        let kind = if self.equals.is_default() {
            "HE_HASHCODE_USE_OBJECT_EQUALS"
        } else {
            "HE_HASHCODE_NO_EQUALS"
        };
        Some(self.bug(kind, LOW_PRIORITY, Some(hash_code)))
    }

    fn check_lonely_equals(&self, hashed: &mut HashedClasses) -> Option<BugInstance> {
        let declared = &self.declared;
        let equals_object = declared.equals_object;
        let name = &self.class.class.name;
        if equals_object.is_some_and(|equals| equals.access & ACC_ABSTRACT != 0)
            || declared.hash_code.is_some()
            || !self.has_equals()
            || self.class.shared.equality.never_equal.borrow().contains(name)
        {
            return None;
        }
        if self.hash_code.is_default() {
            let is_lowered = self.is_abstract || equals_object.is_none();
            let lowered = if declared.is_trivial_equals { 2 } else { i32::from(is_lowered) };
            if lowered == 0 {
                hashed.add_unhashable(name);
            }
            let priority = HIGH_PRIORITY + lowered + i32::from(!self.is_visible);
            return Some(self.bug("HE_EQUALS_USE_HASHCODE", priority, declared.equals));
        }
        let is_from_collection = matches!(
            &self.hash_code,
            Origin::Inherited(found) if found.class.name.starts_with("java/util/Abstract")
        );
        if self.hash_code.is_final() || is_from_collection {
            return None;
        }
        // The original also asks for an inherited abstract `equals`, but only looks for one if there
        // is no `equals` here.
        let is_weak = declared.is_trivial_equals || equals_object.is_none();
        let lowered = if is_weak { 2 } else { i32::from(self.is_abstract) };
        let priority = LOW_PRIORITY - i32::from(declared.has_fields) + lowered;
        Some(self.bug("HE_EQUALS_NO_HASHCODE", priority, declared.equals))
    }

    fn check_inherited_equals(&self) -> Option<BugInstance> {
        let Origin::Inherited(inherited) = &self.equals else { return None };
        if self.has_equals() || self.is_abstract {
            return None;
        }
        let origin = &inherited.class.name;
        if inherited.class.access & ACC_ABSTRACT != 0 {
            let is_default = self.declared.hash_code.is_none() && self.hash_code.is_default();
            let kind = "HE_INHERITS_EQUALS_USE_HASHCODE";
            return is_default.then(|| self.bug(kind, NORMAL_PRIORITY, None));
        }
        if !self.declared.has_fields
            || self.equals.is_final()
            || simple_name(&origin.replace('/', ".")).contains("Abstract")
            || origin == ENUM
        {
            return None;
        }
        let mut bug = self.bug("EQ_DOESNT_OVERRIDE_EQUALS", NORMAL_PRIORITY, None);
        let role = MethodAnnotation::MEANT_TO_OVERRIDE_ROLE;
        let first_line = self.class.source_line((1, 1), (0, 0));
        bug.annotations.push(BugAnnotation::SourceLine(first_line));
        bug.annotations.push(self.class.known_method(&inherited.id, role));
        Some(bug)
    }
}

/// `Lookup.findImplementor`
fn equals_origin(class: &ClassContext, bugs: &mut BugReporter) -> Origin {
    match find_above(class, Some(&class.class.name), EQUALS, bugs) {
        Some(found) if found.class.name != OBJECT && found.class.name != class.class.name => {
            Origin::Inherited(found)
        }
        _ => Origin::Default,
    }
}

/// `Lookup.findSuperImplementor`, which returns the class itself if there is a missing one.
fn hash_code_origin(class: &ClassContext, bugs: &mut BugReporter) -> Origin {
    match find_above(class, class.class.superclass.as_deref(), ("hashCode", "()I"), bugs) {
        Some(found) if found.class.name == OBJECT => Origin::Default,
        Some(found) => Origin::Inherited(found),
        None => Origin::Own,
    }
}

/// Looks in a class and its superclasses.
fn find_above(
    class: &ClassContext,
    first: Option<&str>,
    (name, descriptor): (&str, &str),
    bugs: &mut BugReporter,
) -> Option<FoundMethod> {
    let classes = &class.shared.classes;
    let mut next = first.map(str::to_owned);
    while let Some(current) = next {
        let method = MemberRef { class: &current, name, descriptor };
        if let Some(found) = classes.find_declared_method(method, false) {
            return Some(found);
        }
        let Ok(class) = classes.get(&current) else {
            bugs.report_missing_class(&current);
            return None;
        };
        next = class.superclass.clone();
    }
    None
}
