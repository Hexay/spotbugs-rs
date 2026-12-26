use std::collections::HashMap;

use crate::analysis::{Classes, MemberId};
use crate::bugs::SourceLine;
use crate::stack::{Item, ItemRef};

/// The name and descriptor of a method. The original mixes up those of different classes.
type Signature = (String, String);

/// What the original remembers from one class to the next.
#[derive(Default)]
pub struct Records {
    outside_calls: HashMap<MemberId, Vec<OutsideCall>>,
    inside_calls: HashMap<MemberId, Vec<InsideCall>>,
    lambdas: Vec<LambdaItem>,
    privileged_lambdas: HashMap<Signature, PrivilegedLambda>,
}

/// `CalleeInfo`: a call on a parameter of a public method.
pub struct OutsideCall {
    /// The class in the instruction.
    pub class: String,
    pub called: MemberId,
    pub name: String,
    pub line: SourceLine,
}

/// `CallerInfo`: a call in a privileged action on a variable of the enclosing method.
struct InsideCall {
    class: String,
    field: String,
    line: SourceLine,
}

#[derive(Clone)]
pub struct Lambda {
    pub body: Signature,
    /// The names of the parameters that it gets.
    pub arguments: Vec<Option<String>>,
}

pub struct PrivilegedLambda {
    pub caller: MemberId,
    pub line: SourceLine,
    pub arguments: Vec<Option<String>>,
}

/// An item as key of a `HashMap`, which it can change while it is in there.
struct LambdaItem {
    item: ItemRef,
    /// Stands for the hash code that the map remembers.
    original: Item,
    lambda: Lambda,
}

impl LambdaItem {
    fn is_key(&self, item: &Item) -> bool {
        self.original == *item && *self.item.borrow() == *item
    }
}

impl Records {
    pub fn add_lambda(&mut self, item: ItemRef, lambda: Lambda) {
        let original = item.borrow().clone();
        match self.lambdas.iter_mut().find(|known| known.is_key(&original)) {
            Some(known) => known.lambda = lambda,
            None => self.lambdas.push(LambdaItem { item, original, lambda }),
        }
    }

    pub fn lambda(&self, item: &Item) -> Option<Lambda> {
        let known = self.lambdas.iter().find(|known| known.is_key(item));
        known.map(|known| known.lambda.clone())
    }

    pub fn add_privileged_lambda(&mut self, body: Signature, lambda: PrivilegedLambda) {
        self.privileged_lambdas.insert(body, lambda);
    }

    pub fn privileged_lambda(&self, name: &str, descriptor: &str) -> Option<&PrivilegedLambda> {
        self.privileged_lambdas.get(&(name.to_owned(), descriptor.to_owned()))
    }

    pub fn add_outside_call(&mut self, caller: &MemberId, call: OutsideCall) {
        self.outside_calls.entry(caller.clone()).or_default().push(call);
    }

    pub fn add_inside_call(
        &mut self,
        called: MemberId,
        class: String,
        field: String,
        line: SourceLine,
    ) {
        self.inside_calls.entry(called).or_default().push(InsideCall { class, field, line });
    }

    // The original takes any of several matches, by identity hash codes.
    pub fn outside_call(
        &self,
        caller: &MemberId,
        called: &MemberId,
        name: &str,
    ) -> Option<&OutsideCall> {
        let mut calls = self.outside_calls.get(caller)?.iter();
        calls.find(|call| call.called == *called && call.name == name)
    }

    /// A call in the method that the action repeats, and where it does.
    pub fn call_pair(
        &self,
        caller: &MemberId,
        action: &str,
        classes: &Classes,
    ) -> Option<(&OutsideCall, &SourceLine)> {
        self.outside_calls.get(caller)?.iter().find_map(|outside| {
            let inside = self.inside_calls.get(&outside.called)?.iter().find(|inside| {
                classes.problems.check(classes.get(action)).is_some()
                    && inside.class == action
                    && inside.field.strip_prefix("val$") == Some(&outside.name)
            });
            Some((outside, &inside?.line))
        })
    }
}
