//! Port of `Hierarchy.resolveMethodCallTargets`, the older way to find the methods that a call may
//! run. Unlike `Hierarchy2`, it only finds methods with a body and gives up on missing classes.

use std::rc::Rc;

use super::classes::Lookup;
use super::{Classes, FoundMethod, Subtypes};
use crate::classfile::{ClassFile, MemberRef};
use crate::java::{hash_all, string_hash, JavaHash, JavaHashMap};

const OBJECT: &str = "java/lang/Object";
const ACC_STATIC: u16 = 0x0008;
const ACC_FINAL: u16 = 0x0010;
const ACC_NATIVE: u16 = 0x0100;
const ACC_ABSTRACT: u16 = 0x0400;

/// `JavaClassAndMethod`
#[derive(PartialEq, Eq)]
struct Key(String, String, String);

impl JavaHash for Key {
    fn java_hash(&self) -> i32 {
        let Self(class, name, descriptor) = self;
        string_hash(class).wrapping_add(hash_all(&[string_hash(descriptor), string_hash(name)]))
    }
}

/// The methods found so far, in the order of a `HashSet`.
#[derive(Default)]
struct Targets(JavaHashMap<Key, FoundMethod>);

impl Targets {
    fn add(&mut self, found: FoundMethod) {
        let id = &found.id;
        let key = Key(id.class.replace('/', "."), id.name.clone(), id.descriptor.clone());
        if !self.0.contains_key(&key) {
            self.0.insert(key, found);
        }
    }

    fn into_vec(self) -> Vec<FoundMethod> {
        self.0.iter().map(|(_, found)| found.clone()).collect()
    }
}

impl Classes<'_> {
    /// The class of `method` is that of the object, or an array descriptor. `can_be_subtype` is
    /// false for `invokespecial`, or if the object is known to be of exactly this class.
    pub fn concrete_targets(
        &self,
        method: MemberRef,
        can_be_subtype: bool,
        subtypes: &Subtypes,
    ) -> Lookup<Vec<FoundMethod>> {
        let mut targets = Targets::default();
        if method.class.starts_with('[') {
            let object = self.get(OBJECT)?;
            let found = find_method(&object, method, |access| access & ACC_STATIC == 0);
            return Ok(found.into_iter().collect());
        }
        let first = self.concrete_method(method)?;
        let is_final = first.as_ref().is_some_and(|first| {
            (first.class.access | first.member().access) & ACC_FINAL != 0
        });
        first.into_iter().for_each(|first| targets.add(first));
        if can_be_subtype && !is_final && method.class != OBJECT {
            for class in subtypes.all_in_order(self, method.class).iter() {
                let method = MemberRef { class, ..method };
                let found = self.find_declared_method(method, false);
                let found = found.filter(|found| found.member().access & ACC_ABSTRACT == 0);
                found.into_iter().for_each(|found| targets.add(found));
            }
        }
        Ok(targets.into_vec())
    }

    /// `findInvocationLeastUpperBound` for `CONCRETE_METHOD`: static or not does not matter.
    pub fn concrete_method(&self, method: MemberRef) -> Lookup<Option<FoundMethod>> {
        let is_array = method.class.starts_with('[');
        let mut class = self.java_class(if is_array { OBJECT } else { method.class })?;
        loop {
            let is_concrete = |access: u16| access & (ACC_ABSTRACT | ACC_NATIVE) == 0;
            if let Some(found) = find_method(&class, method, is_concrete) {
                return Ok(Some(found));
            }
            match self.superclass(&class)? {
                Some(superclass) => class = superclass,
                None => return Ok(None),
            }
        }
    }
}

fn find_method(
    class: &Rc<ClassFile>,
    method: MemberRef,
    accepts: impl Fn(u16) -> bool,
) -> Option<FoundMethod> {
    let index = class.methods.iter().position(|known| {
        known.name == method.name && known.descriptor == method.descriptor && accepts(known.access)
    })?;
    Some(FoundMethod::new(class.clone(), index))
}
