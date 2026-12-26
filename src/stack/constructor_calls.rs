//! The part of `FieldSummary` about what constructors call.

use std::collections::{HashMap, HashSet};

use crate::analysis::{Classes, MemberId, ProgramPoint, ProgramPoints};
use crate::java::JavaHashMap;

#[derive(Default)]
pub struct ConstructorCalls {
    /// The constructor of the superclass that a constructor calls, if it has parameters.
    super_calls: HashMap<MemberId, MemberId>,
    /// Methods with the constructors of superclasses that call what they override.
    upcalls: JavaHashMap<MemberId, ProgramPoints>,
    calling_overridden: HashSet<String>,
}

impl ConstructorCalls {
    pub fn add_super_call(&mut self, constructor: MemberId, called: MemberId) {
        if called.descriptor != "()V" {
            self.super_calls.insert(constructor, called);
        }
    }

    pub fn super_call(&self, constructor: &MemberId) -> Option<&MemberId> {
        self.super_calls.get(constructor)
    }

    pub fn add_upcall(&mut self, from: ProgramPoint, called: MemberId) {
        self.calling_overridden.insert(from.method.class.clone());
        self.upcalls.compute_if_absent(called, ProgramPoints::new).insert(from, ());
    }

    /// `getCalledFromSuperConstructor`: the return type of the method does not matter.
    pub fn upcalls(&self, superclass: &str, method: &MemberId) -> Option<&ProgramPoints> {
        let parameters = |id: &MemberId| id.descriptor.split(')').next().map(str::to_owned);
        let mut calls = self.upcalls.iter().filter(|(called, _)| {
            called.name == method.name
                && called.class == method.class
                && parameters(called) == parameters(method)
        });
        let is_calling = self.calling_overridden.contains(superclass);
        is_calling.then(|| calls.next()).flatten().map(|(_, points)| points)
    }

    /// `callsOverriddenMethodsFromSuperConstructor`
    pub fn superclass_calls_overridden(&self, classes: &Classes, class: &str) -> bool {
        let superclass_of = |name: &str| {
            classes.problems.check_anywhere(classes.get(name))?.superclass.clone()
        };
        let mut superclass = superclass_of(class);
        while let Some(name) = superclass {
            if self.calling_overridden.contains(&name) {
                return true;
            }
            superclass = superclass_of(&name);
        }
        false
    }
}
