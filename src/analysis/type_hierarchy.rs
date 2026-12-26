//! Port of the questions about types that `Subtypes2` answers.

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;

use super::classes::{Classes, Lookup, MissingClass, OBJECT};
use crate::classfile::ClassFile;
use crate::fast_hash::{FastMap, FastSet};
use crate::java::JavaHashMap;
use crate::types::Type;

const ACC_INTERFACE: u16 = 0x0200;
const THROWABLE: &str = "java/lang/Throwable";
const UNCHECKED: [&str; 2] = ["java/lang/RuntimeException", "java/lang/Error"];

/// The answer can depend on the order of the two types, and the original remembers the first
/// answer for both orders. The key is sorted.
#[derive(Default)]
pub(super) struct CommonSuperclasses(RefCell<HashMap<(String, String), Type>>);

/// `supertypeSetMap`
#[derive(Default)]
pub(super) struct Supertypes(RefCell<FastMap<String, Rc<AllSupertypes>>>);

#[derive(Default)]
struct AllSupertypes {
    names: FastSet<String>,
    /// Whether one of the classes is missing.
    is_incomplete: bool,
}

impl Classes<'_> {
    /// `Subtypes2.isSubtype` for slashed names.
    pub fn is_known_subtype(&self, name: &str, supertype: &str) -> Lookup<bool> {
        if name == supertype || supertype == OBJECT {
            return Ok(true);
        }
        if name == OBJECT {
            return Ok(false);
        }
        if let Ok(class) = self.get(name) {
            let superclass = class.superclass.as_deref();
            if superclass == Some(supertype) || class.interfaces.iter().any(|i| i == supertype) {
                return Ok(true);
            }
            if class.interfaces.is_empty() && matches!(superclass, None | Some(OBJECT)) {
                return Ok(false);
            }
        }
        self.has_supertype(name, supertype)
    }

    /// `Hierarchy.isUncheckedException`, for a slashed name.
    pub fn is_unchecked_exception(&self, name: &str) -> Lookup<bool> {
        let superclass = self.get(name).ok().and_then(|class| class.superclass.clone());
        let is_unchecked = |name: &str| UNCHECKED.contains(&name);
        if name == THROWABLE || is_unchecked(name) || superclass.as_deref().is_some_and(is_unchecked) {
            return Ok(true);
        }
        // An incomplete hierarchy hides the second answer.
        Ok(self.has_supertype(name, UNCHECKED[0])? || self.has_supertype(name, UNCHECKED[1])?)
    }

    /// `getSupertypeQueryResults(...).containsType(...)`
    fn has_supertype(&self, name: &str, supertype: &str) -> Lookup<bool> {
        self.resolve(name);
        if name == supertype {
            return Ok(true);
        }
        let known = self.supertypes.0.borrow().get(name).cloned();
        let supertypes = known.unwrap_or_else(|| {
            let found = Rc::new(self.find_supertypes(name));
            self.supertypes.0.borrow_mut().insert(name.to_owned(), found.clone());
            found
        });
        match supertypes.names.contains(supertype) {
            true => Ok(true),
            // The original does not say which class it is.
            false if supertypes.is_incomplete => Err(MissingClass::unnamed()),
            false => Ok(false),
        }
    }

    /// Throws if the class itself is broken.
    fn find_supertypes(&self, name: &str) -> AllSupertypes {
        let mut found = AllSupertypes::default();
        let mut work = vec![name.to_owned()];
        while let Some(name) = work.pop() {
            let Ok(class) = self.get(&name) else {
                found.is_incomplete = true;
                continue;
            };
            let supertypes = self.linked_supertypes(&class);
            work.extend(supertypes.filter(|name| found.names.insert((*name).clone())).cloned());
        }
        found
    }

    /// `Subtypes2.isSubtype` for reference types.
    pub fn is_subtype_of(&self, subtype: &Type, supertype: &Type) -> Lookup<bool> {
        let object = Type::object();
        if subtype.java_equals(supertype) || supertype.java_equals(&object) {
            return Ok(true);
        }
        if subtype.java_equals(&object) {
            return Ok(false);
        }
        match (subtype, supertype) {
            (Type::Array(..), _) if supertype.class_name().is_some() => {
                let names = ["java.io.Serializable", "java.lang.Cloneable"];
                Ok(names.iter().any(|name| supertype.java_equals(&Type::of_class(name))))
            }
            (Type::Array(sub, m), Type::Array(superior, n)) => {
                if m < n || !superior.is_object() {
                    Ok(false)
                } else if m > n {
                    self.is_subtype_of(&Type::Array(sub.clone(), m - n), superior)
                } else if sub.is_object() {
                    self.is_object_subtype(sub, superior)
                } else {
                    Ok(false)
                }
            }
            _ => self.is_object_subtype(subtype, supertype),
        }
    }

    fn is_object_subtype(&self, subtype: &Type, supertype: &Type) -> Lookup<bool> {
        match (subtype.class_name(), supertype.class_name()) {
            (Some(a), Some(b)) => {
                self.is_known_subtype(&a.replace('.', "/"), &b.replace('.', "/"))
            }
            _ => Ok(false),
        }
    }

    /// `Subtypes2.getFirstCommonSuperclass` for reference types other than null.
    pub fn first_common_superclass(&self, a: &Type, b: &Type) -> Lookup<Type> {
        if a.java_equals(b) {
            return Ok(a.clone());
        }
        match (a, b) {
            (Type::Array(x, m), Type::Array(y, n)) if m == n => match x.is_object() && y.is_object()
            {
                true => Ok(Type::array_of(self.first_common_superclass(x, y)?, *m)),
                false => Ok(object_array(m - 1)),
            },
            (Type::Array(x, m), Type::Array(y, n)) => match x.is_object() && y.is_object() {
                true => Ok(object_array(*m.min(n))),
                false if *m.min(n) == 1 => Ok(Type::object()),
                false => Ok(object_array(m.abs_diff(*n))),
            },
            (Type::Object(x), Type::Object(y)) => {
                let key = if x <= y { (x, y) } else { (y, x) };
                let key = (key.0.to_string(), key.1.to_string());
                if let Some(known) = self.common_superclasses.0.borrow().get(&key) {
                    return Ok(known.clone());
                }
                let common = self.common_superclass_of_objects(a, b)?;
                self.common_superclasses.0.borrow_mut().insert(key, common.clone());
                Ok(common)
            }
            _ => self.common_superclass_of_objects(a, b),
        }
    }

    fn common_superclass_of_objects(&self, a: &Type, b: &Type) -> Lookup<Type> {
        let (Some(a_name), Some(b_name)) = (a.class_name(), b.class_name()) else {
            return Ok(Type::object());
        };
        let a_name = a_name.replace('.', "/");
        let b_name = b_name.replace('.', "/");
        self.get_resolved(&a_name)?;
        self.get_resolved(&b_name)?;
        let a_supertypes = self.all_supertypes(&a_name);
        let b_supertypes = self.all_supertypes(&b_name);
        if b_supertypes.contains_key(&a_name) {
            return Ok(a.clone());
        }
        if a_supertypes.contains_key(&b_name) {
            return Ok(b.clone());
        }
        let a_line = self.superclass_line(&a_name)?;
        let b_line = self.superclass_line(&b_name)?;
        let pairs = a_line.iter().rev().zip(b_line.iter().rev());
        if let Some((common, _)) = pairs.take_while(|(a, b)| a == b).last() {
            if common != OBJECT {
                return Ok(Type::of_class(common));
            }
        }
        let is_shared = |name: &&String| *name != OBJECT && b_supertypes.contains_key(name);
        let shared: Vec<&String> = a_supertypes.keys().filter(is_shared).collect();
        let is_near = |name: &&&String| {
            [&a_name, &b_name].iter().any(|near| package(near) == package(name))
        };
        let best = shared.iter().find(is_near).or(shared.first());
        Ok(best.map_or_else(Type::object, |name| Type::of_class(name)))
    }

    /// The class itself and its superclasses, nearest first.
    fn superclass_line(&self, name: &str) -> Lookup<Vec<String>> {
        let mut line = Vec::new();
        let mut next = Some(name.to_owned());
        while let Some(name) = next {
            if line.contains(&name) {
                return Err(MissingClass::unnamed());
            }
            next = self.get(&name)?.superclass.clone();
            line.push(name);
        }
        Ok(line)
    }

    /// In the iteration order of the original.
    fn all_supertypes(&self, name: &str) -> JavaHashMap<String, ()> {
        let mut all = JavaHashMap::new();
        let mut work = VecDeque::from([(name.to_owned(), false)]);
        while let Some((name, is_interface)) = work.pop_front() {
            if all.contains_key(&name) {
                continue;
            }
            match self.get(&name) {
                Ok(class) => {
                    if is_interface_class(&class) {
                        work.push_back((OBJECT.to_owned(), false));
                    }
                    let is_superclass = |name| class.superclass.as_ref() == Some(name);
                    let supertypes = self.linked_supertypes(&class);
                    work.extend(supertypes.map(|name| (name.clone(), !is_superclass(name))));
                }
                Err(_) if is_interface => work.push_back((OBJECT.to_owned(), false)),
                Err(_) => {}
            }
            all.insert(name, ());
        }
        all
    }
}

fn is_interface_class(class: &ClassFile) -> bool {
    class.access & ACC_INTERFACE != 0
}

fn object_array(dimensions: usize) -> Type {
    if dimensions == 0 { Type::object() } else { Type::array_of(Type::object(), dimensions) }
}

fn package(name: &str) -> &str {
    name.rsplit_once('/').map_or("", |(package, _)| package)
}
