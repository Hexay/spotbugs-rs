//! Values that are null on some path and then certainly dereferenced.

use std::collections::{BTreeMap, BTreeSet};

use super::calls::parameter;
use super::finder::GuaranteedDeref;
use super::properties::*;
use super::MethodSearch;
use crate::analysis::Accessed;
use crate::bugs::{
    BugAnnotation, FieldAnnotation, MethodAnnotation, SourceLine, WarningProperties,
    HIGH_PRIORITY, NORMAL_PRIORITY,
};
use crate::cfg::{Location, NONNULL2Z, NULL2Z};
use crate::classfile::instructions::op;
use crate::dataflow::{NullValue, RequiredUse, ValueNumber};
use crate::detect::method_context::line_at;
use crate::nullness::asserts_first_parameter;

const READ_LINE: &str = "NP_DEREFERENCE_OF_READLINE_VALUE";
const RETURNED: &str = "NP_NULL_ON_SOME_PATH_FROM_RETURN_VALUE";

impl GuaranteedDeref {
    fn always_has(&self, flags: u8) -> bool {
        self.nulls.iter().all(|null| null.has_flags(flags))
    }

    fn is_on_exception_path(&self) -> bool {
        self.nulls.iter().all(|null| null.is_on_exception_path())
    }

    fn general_kind(&self) -> &'static str {
        let is_single = self.dereferenced.len() <= 1;
        match (is_single, self.is_on_exception_path()) {
            _ if self.always_has(NullValue::READ_LINE) => READ_LINE,
            _ if self.always_has(NullValue::RETURNED) => RETURNED,
            (false, false) => "NP_GUARANTEED_DEREF",
            (false, true) => "NP_GUARANTEED_DEREF_ON_EXCEPTION_PATH",
            (true, false) => "NP_NULL_ON_SOME_PATH",
            (true, true) => "NP_NULL_ON_SOME_PATH_EXCEPTION",
        }
    }
}

/// What a single dereference tells about the bug.
struct Reason {
    kind: &'static str,
    priority: i32,
    annotations: Vec<BugAnnotation>,
}

impl MethodSearch<'_, '_> {
    /// `foundGuaranteedNullDeref`
    pub(super) fn report_guaranteed(&mut self, deref: &GuaranteedDeref) {
        if deref.value.has_flag(ValueNumber::CLASS_OBJECT) {
            return;
        }
        let is_read_line = deref.always_has(NullValue::READ_LINE);
        let checks = |at: &Location| self.is_followed_by_assertion(*at);
        let is_checked_later = deref.always_has(NullValue::CHECK_FOR_NULL)
            && !is_read_line
            && deref.dereferenced.iter().all(checks);
        if is_checked_later || deref.doomed.values().all(checks) || deref.dereferenced.is_empty() {
            return;
        }

        let is_too_many = deref.doomed.len() > 3 && deref.doomed.len() > deref.assigned.len();
        let sources: Vec<Location> = if is_too_many {
            deref.assigned.iter().copied().collect()
        } else {
            deref.doomed.values().copied().collect()
        };
        let known_null = self.lines_by_position(&sources);
        let Some(Reason { mut kind, mut priority, annotations }) = self.reason(deref) else {
            return;
        };
        if known_null.values().all(|line| self.follows_many_null_tests(line.bytecode.0)) {
            if matches!(kind, "NP_NULL_ON_SOME_PATH" | "NP_GUARANTEED_DEREF") {
                kind = "NP_NULL_ON_SOME_PATH_MIGHT_BE_INFEASIBLE";
            } else {
                priority += 1;
            }
        }

        let mut bug = self.method.plain_bug(kind, priority);
        bug.annotations.extend(annotations);
        bug.annotations.push(match deref.variable.clone() {
            BugAnnotation::Field(field) => {
                BugAnnotation::Field(FieldAnnotation { role: "FIELD_CONTAINS_VALUE", ..field })
            }
            variable => variable,
        });
        let is_relaxed = self.method.class.shared.is_relaxed;
        self.guaranteed_properties(deref).decorate(&mut bug, is_relaxed);

        if kind == READ_LINE {
            let mut known = known_null.values().map(|line| line.bytecode.1);
            let source = known.next().filter(|_| known.next().is_none()).unwrap_or(-9999);
            for at in &deref.dereferenced {
                if self.position(*at) != source + 3 {
                    self.accumulate(bug.clone(), self.line(*at, SourceLine::DEFAULT_ROLE));
                    // The original reports the same object again, without its priority.
                    bug.priority = NORMAL_PRIORITY;
                }
            }
            return;
        }
        let mut lines = Vec::new();
        for at in &deref.dereferenced {
            let usage = self.required_use(*at, deref.value);
            lines.push(self.line(*at, usage.map_or("SOURCE_LINE_DEREF", RequiredUse::role)));
        }
        let assigned = deref.assigned.first().filter(|_| !is_too_many && deref.assigned.len() == 1);
        if let Some(assigned) = assigned {
            let line = self.line(*assigned, "SOURCE_LINE_NULL_VALUE");
            let is_known = known_null.values().any(|known| known.lines.0 == line.lines.0);
            if line.lines.0 > 0 && !is_known {
                lines.push(line);
            }
        }
        let known_null = known_null.into_values();
        lines.extend(known_null.map(|line| SourceLine { role: "SOURCE_LINE_KNOWN_NULL", ..line }));
        bug.annotations.extend(lines.into_iter().map(BugAnnotation::SourceLine));
        self.bugs.report(bug);
    }

    /// The first location of each line, or all of them without a line table.
    fn lines_by_position(&self, locations: &[Location]) -> BTreeMap<(i32, i32), SourceLine> {
        let mut lines = BTreeMap::new();
        for at in locations {
            let line = self.line(*at, SourceLine::DEFAULT_ROLE);
            let pc = if line.lines.0 == -1 { line.bytecode.0 } else { 0 };
            lines.entry((line.lines.0, pc)).or_insert(line);
        }
        lines
    }

    /// `None` if the bug is not reported.
    fn reason(&self, deref: &GuaranteedDeref) -> Option<Reason> {
        let priority = if deref.is_at_statement { HIGH_PRIORITY } else { NORMAL_PRIORITY };
        let mut reason = Reason { kind: deref.general_kind(), priority, annotations: Vec::new() };
        let single = deref.dereferenced.first().filter(|_| deref.dereferenced.len() == 1);
        let Some(at) = single.copied() else { return Some(reason) };
        let Some(usage) = self.required_use(at, deref.value) else { return Some(reason) };
        if deref.always_has(NullValue::RETURNED) {
            reason.priority = NORMAL_PRIORITY;
            return Some(reason);
        }
        let class = self.method.class;
        match usage {
            RequiredUse::Dereferenced | RequiredUse::NullChecked => {}
            RequiredUse::Returned => {
                let method = self.method.method;
                let special = match (method.name.as_str(), method.descriptor.as_str()) {
                    ("clone", "()Ljava/lang/Object;") => Some("NP_CLONE_COULD_RETURN_NULL"),
                    ("toString", "()Ljava/lang/String;") => Some("NP_TOSTRING_COULD_RETURN_NULL"),
                    _ => None,
                };
                if special.is_some() {
                    reason.priority = NORMAL_PRIORITY;
                }
                reason.kind = special.unwrap_or("NP_NONNULL_RETURN_VIOLATION");
            }
            RequiredUse::Stored(field) => {
                reason.kind = "NP_STORE_INTO_NONNULL_FIELD";
                if let BugAnnotation::Field(field) = class.known_field(&field.id) {
                    let stored = FieldAnnotation { role: "FIELD_STORED", ..field };
                    reason.annotations.push(BugAnnotation::Field(stored));
                }
            }
            RequiredUse::Passed(method, index) => {
                let is_assertion = asserts_first_parameter(&method.name, &method.descriptor);
                if self.is_safe_parsing(method, at) || *index == 0 && is_assertion {
                    return None;
                }
                reason.kind = "NP_NULL_PARAM_DEREF";
                let knowledge = self.analyses.knowledge();
                let role = MethodAnnotation::CALLED_ROLE;
                if let Some(Accessed::Method(target)) =
                    knowledge.members.accessed(knowledge.classes, method)
                {
                    let target = knowledge.members.method(
                        knowledge.classes,
                        target.as_ref(),
                        target.is_static,
                    );
                    reason.annotations.push(class.known_method(&target, role));
                } else {
                    reason.annotations.push(class.known_method(method, role));
                    reason.annotations.push(parameter(*index, "INT_MAYBE_NULL_ARG"));
                }
            }
        }
        Some(reason)
    }

    fn guaranteed_properties(&self, deref: &GuaranteedDeref) -> WarningProperties {
        let mut properties = WarningProperties::default();
        let dereferenced: Vec<Location> = deref.dereferenced.iter().copied().collect();
        self.add_location_properties(&mut properties, &dereferenced, false);
        if deref.is_on_exception_path() {
            properties.add(ALWAYS_ON_EXCEPTION_PATH);
        }
        let position = |at: &Location| self.position(*at);
        let first = dereferenced.iter().map(position).min().unwrap_or(0);
        let assigned = deref.assigned.iter().map(position).max();
        let doomed = deref.doomed.values().map(position).max();
        let farthest = assigned.into_iter().chain(doomed).min();
        if assigned.is_some() && farthest.is_some_and(|source| first - source > 100) {
            properties.add(LONG_RANGE_NULL_SOURCE);
        }
        properties
    }

    /// `hasManyPreceedingNullTests`
    fn follows_many_null_tests(&self, pc: i32) -> bool {
        let is_test = |at: &Location| {
            let opcode = self.cfg.code.instruction(at.handle).opcode;
            matches!(opcode, op::IFNULL | op::IFNONNULL | NULL2Z | NONNULL2Z)
        };
        let tests = self.cfg.locations().filter(is_test).map(|at| self.position(at));
        tests.filter(|test| (pc - 30..pc).contains(test)).collect::<BTreeSet<_>>().len() > 2
    }

    /// `callToAssertionMethod`: in the same line, or nearby if lines are unknown.
    fn is_followed_by_assertion(&self, at: Location) -> bool {
        let code = &self.cfg.code;
        let first = self.position(at);
        let table = self.method.line_numbers();
        let line_of = |pc: i32| table.map(|table| line_at(table, pc as usize));
        for handle in at.handle..code.handles().end {
            let pc = code.position(handle);
            let is_far = match line_of(pc) {
                None => pc > first + 15,
                line => line != line_of(first) && pc > first + 3,
            };
            if is_far {
                return false;
            }
            let instruction = code.instruction(handle);
            let called = instruction.reference().filter(|_| instruction.is_call());
            if called.is_some_and(|called| {
                called.name == "requireNonNull" && called.class == "java/util/Objects"
                    || called.name.starts_with("check")
                    || called.name.starts_with("assert")
            }) {
                return true;
            }
        }
        false
    }
}
