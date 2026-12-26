use std::collections::{BTreeSet, HashMap, HashSet};

use super::known::known_exceptions;
use crate::analysis::Classes;
use crate::classfile::MemberRef;
use crate::java::JavaHashMap;

/// What the methods of a class throw, by the names from `qualified_name`.
#[derive(Default)]
pub struct ThrownExceptions {
    exceptions: HashMap<String, BTreeSet<String>>,
    /// The methods that a method calls, with the exceptions that are caught around any of the
    /// calls. An empty name stands for a call outside of `try` blocks.
    calls: HashMap<String, JavaHashMap<String, BTreeSet<String>>>,
}

impl ThrownExceptions {
    pub fn add_all(&mut self, method: &str, exceptions: impl IntoIterator<Item = String>) {
        self.exceptions.entry(method.to_owned()).or_default().extend(exceptions);
    }

    pub fn add_call(&mut self, caller: &str, called: &str, mut handlers: Vec<&str>) {
        if handlers.is_empty() {
            handlers.push("");
        }
        let calls = self.calls.entry(caller.to_owned()).or_default();
        let known = calls.compute_if_absent(called.to_owned(), BTreeSet::new);
        known.extend(handlers.into_iter().map(str::to_owned));
    }

    /// `getUnhandledExThrowsInMethod`. A method counts only where it is reached first, so that the
    /// order of the calls matters.
    pub fn unhandled(
        &self,
        classes: &Classes,
        method: &str,
        visited: &mut HashSet<String>,
    ) -> BTreeSet<String> {
        if !visited.insert(method.to_owned()) {
            return BTreeSet::new();
        }
        let mut found: BTreeSet<_> =
            known_exceptions(method).iter().map(|name| (*name).to_owned()).collect();
        found.extend(self.exceptions.get(method).into_iter().flatten().cloned());
        for (called, handlers) in self.calls.get(method).into_iter().flat_map(JavaHashMap::iter) {
            let thrown = self.unhandled(classes, called, visited);
            found.extend(thrown.into_iter().filter(|exception| {
                !handlers.iter().all(|handler| is_handled(classes, exception, handler))
            }));
        }
        found
    }
}

/// Whether the exception is an instance of the caught one; false if a superclass is missing.
pub fn is_handled(classes: &Classes, exception: &str, caught: &str) -> bool {
    let superclasses = || classes.java_class(exception).and_then(|class| classes.superclasses(&class));
    exception == caught
        || classes
            .problems
            .check(superclasses())
            .is_some_and(|found| found.iter().any(|superclass| superclass.name == caught))
}

/// `a.b.C.method : (Ljava.lang.String;)V`
pub fn qualified_name(method: MemberRef) -> String {
    let MemberRef { class, name, descriptor } = method;
    format!("{}.{name} : {}", class.replace('/', "."), descriptor.replace('/', "."))
}
