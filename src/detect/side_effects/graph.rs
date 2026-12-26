use std::collections::HashMap;

use super::known::{is_object_only, is_probably_pure, is_pure};
use super::{returns_nothing, Call, EffectCollector, MethodId, Status, Target};
use crate::analysis::{Classes, MemberId};

/// The status of one method while its calls are added up.
pub struct Summary {
    pub status: Status,
    /// The calls that can still change the status.
    pub calls: Vec<Call>,
    /// `uselessVoidCandidate`
    pub may_be_useless: bool,
}

impl Summary {
    pub fn new(status: Status) -> Self {
        Self { status, calls: Vec::new(), may_be_useless: false }
    }

    /// `sawCall`; `classes` are given in the final pass, when no more methods will be visited.
    pub fn add_call(
        &mut self,
        call: Call,
        statuses: &HashMap<MethodId, Status>,
        classes: Option<&Classes>,
    ) {
        if self.status == Status::SideEffect {
            return;
        }
        let method = &call.method;
        let status = if is_pure(method) {
            Status::PURE
        } else if is_object_only(method) {
            Status::ObjectOnly { is_sure: true }
        } else {
            statuses.get(method).copied().unwrap_or_else(|| match classes {
                Some(classes) if is_probably_pure(method, classes) => Status::PURE,
                Some(_) => Status::SideEffect,
                None => Status::NoSideEffect { is_sure: false },
            })
        };
        match (status, &call.target) {
            (Status::NoSideEffect { is_sure: true }, _) => {
                // Such a call shows that the caller is meant to have some effect.
                if returns_nothing(method) && method.name != "<init>" {
                    self.may_be_useless = false;
                }
            }
            (Status::NoSideEffect { is_sure: false }, _)
            | (Status::ObjectOnly { is_sure: false }, Target::New) => self.add_unsure(call),
            (Status::SideEffect, _) | (Status::ObjectOnly { .. }, Target::Other) => {
                self.status = Status::SideEffect;
            }
            (Status::ObjectOnly { is_sure: true }, Target::New) => {}
            (Status::ObjectOnly { is_sure: true }, Target::This) => {
                self.status = self.status.to_object_only();
            }
            (Status::ObjectOnly { .. }, _) => {
                self.status = self.status.to_object_only();
                self.add_unsure(call);
            }
        }
    }

    fn add_unsure(&mut self, call: Call) {
        self.calls.push(call);
        self.status = self.status.with_certainty(false);
    }
}

impl EffectCollector {
    pub fn store(&mut self, method: &MethodId, summary: Summary) {
        self.statuses.insert(method.clone(), summary.status);
        if summary.status.is_sure() {
            self.calls.remove(method);
        } else {
            self.calls.insert(method.clone(), summary.calls);
        }
    }

    /// `computeFinalStatus`
    pub fn resolve(&mut self, classes: &Classes) {
        let mut has_changed = true;
        while has_changed {
            has_changed = false;
            let methods: Vec<MethodId> = self.calls.keys().cloned().collect();
            for method in methods {
                has_changed |= self.resolve_method(&method, classes);
            }
        }
        for method in self.calls.keys().cloned().collect::<Vec<_>>() {
            self.resolve_cycle(&method, classes);
        }
    }

    fn resolve_method(&mut self, method: &MethodId, classes: &Classes) -> bool {
        let previous = self.statuses[method];
        let calls = &self.calls[method];
        let mut summary = Summary::new(previous.with_certainty(true));
        summary.may_be_useless = self.useless_candidates.contains(method);
        for call in calls {
            summary.add_call(call.clone(), &self.statuses, Some(classes));
        }
        if !summary.may_be_useless || !matches!(summary.status, Status::NoSideEffect { .. }) {
            self.useless_candidates.remove(method);
        }
        let has_changed = summary.status != previous || summary.calls != *calls;
        if has_changed {
            self.store(method, summary);
        }
        has_changed
    }

    /// Methods that only wait for each other have no side effect.
    fn resolve_cycle(&mut self, method: &MethodId, classes: &Classes) {
        let is_pure_so_far =
            |method| matches!(self.statuses.get(method), Some(Status::NoSideEffect { .. }));
        let calls = &self.calls[method];
        if !is_pure_so_far(method) || !calls.iter().all(|call| is_pure_so_far(&call.method)) {
            return;
        }
        let is_harmless = |call: &Call| {
            method.is_static
                || call.method == *method && call.target == Target::This
                || cannot_be_overridden(&call.method, classes)
        };
        if !calls.iter().all(is_harmless) {
            self.useless_candidates.remove(method);
        }
        self.statuses.insert(method.clone(), Status::PURE);
    }
}

fn cannot_be_overridden(method: &MemberId, classes: &Classes) -> bool {
    use crate::detect::context::{ACC_FINAL, ACC_PROTECTED, ACC_PUBLIC};
    classes.find_declared_method(method.as_ref(), method.is_static).is_some_and(|found| {
        let access = found.member().access;
        access & ACC_FINAL != 0 || access & (ACC_PUBLIC | ACC_PROTECTED) == 0
    })
}
