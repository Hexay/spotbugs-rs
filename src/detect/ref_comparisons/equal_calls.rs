//! Calls that compare objects like `equals`: `checkEqualsComparison`.

use super::Search;
use crate::bugs::{BugAnnotation, MethodAnnotation, LOW_PRIORITY, NORMAL_PRIORITY};
use crate::cfg::Location;
use crate::classfile::instructions::op;
use crate::classfile::MemberRef;
use crate::dataflow::Result;
use crate::detect::equality::{Comparison, Compatibility};
use crate::detect::test_cases::is_likely_test;
use crate::java::JavaHashMap;
use crate::types::Type;

impl Search<'_, '_> {
    pub(super) fn check_equals(&mut self, at: Location, called: MemberRef) -> Result<()> {
        let code = &self.analyses.cfg.code;
        let next = code.next(at.handle).map(|handle| code.instruction(handle));
        let next = next.filter(|next| next.opcode == op::INVOKESTATIC);
        if next.and_then(|next| next.member()).is_some_and(|next| next.name == "assertFalse") {
            return Ok(());
        }
        let operands = self.operands(at)?;
        let [left, right] = &operands;
        if operands.iter().any(|kind| matches!(kind, Type::Top | Type::Bottom)) {
            return Ok(());
        }
        let (class, shared) = (self.method.class, self.method.class.shared);
        let is_static = code.instruction(at.handle).opcode == op::INVOKESTATIC;
        let is_test = is_likely_test(class, self.method.method);
        if matches!(right, Type::Null) {
            return if is_test { Ok(()) } else { self.check_null(at, called, is_static) };
        }
        // TODO: log an error for operands that are not objects.
        if matches!(left, Type::Null) || !operands.iter().all(Type::is_reference) {
            return Ok(());
        }
        let annotation = is_static.then(|| BugAnnotation::Method(class.called_method(called, true)));
        let found = Comparison { shared, is_identity: false }.of(left, right);
        if operands.iter().all(|kind| matches!(kind, Type::Array(..))) {
            let as_identity = Comparison { shared, is_identity: true }.of(left, right);
            let kind = if as_identity.priority() <= NORMAL_PRIORITY {
                "EC_INCOMPATIBLE_ARRAY_COMPARE"
            } else if is_static && called.class == "org/testng/Assert" {
                return Ok(());
            } else {
                "EC_BAD_ARRAY_COMPARE"
            };
            let mut bug = self.mismatch(kind, NORMAL_PRIORITY, at, &operands);
            bug.annotations.extend(annotation);
            self.accumulate(bug, at);
            return Ok(());
        }
        if found.priority() >= LOW_PRIORITY {
            self.remember_equals(at, &operands);
        }
        if found.priority() > LOW_PRIORITY {
            return Ok(());
        }
        let descriptors = [left.descriptor(), right.descriptor()];
        let targets = class.equals_methods(&descriptors[0]);
        let in_order = targets.iter().map(|target| &target.id);
        let mut priority = found.priority() + i32::from(is_test);
        let mut used = Vec::new();
        let kind = match found {
            Compatibility::ArrayAndNonArray => {
                priority += 2 * i32::from(class.are_comparable(&targets, &descriptors[1]));
                "EC_ARRAY_AND_NONARRAY"
            }
            Compatibility::IncompatibleClasses => {
                if descriptors.iter().all(|descriptor| descriptor.starts_with("Ljava")) {
                    priority = found.priority();
                }
                priority += 2 * i32::from(class.are_comparable(&targets, &descriptors[1]));
                let mut hashed = JavaHashMap::new();
                for target in &targets {
                    hashed.insert(target.id.clone(), ());
                }
                let in_hash_order: Vec<_> = hashed.keys().collect();
                used = class.equals_used(in_hash_order.into_iter());
                "EC_UNRELATED_TYPES"
            }
            Compatibility::UnrelatedClassAndInterface
            | Compatibility::UnrelatedFinalClassAndInterface => {
                used = class.equals_used(in_order);
                "EC_UNRELATED_CLASS_AND_INTERFACE"
            }
            Compatibility::UnrelatedInterfaces => {
                used = class.equals_used(in_order);
                "EC_UNRELATED_INTERFACES"
            }
            _ => "EC_UNRELATED_TYPES",
        };
        let mut bug = self.mismatch(kind, priority, at, &operands);
        bug.annotations.extend(used);
        bug.annotations.extend(annotation);
        self.accumulate(bug, at);
        Ok(())
    }

    /// The argument is the constant null.
    fn check_null(&mut self, at: Location, called: MemberRef, is_static: bool) -> Result<()> {
        let nulls = self.analyses.null_values()?.at(at)?.frame;
        let source = self.method.top_value_source(self.analyses, at).ok().flatten();
        if !nulls.is_valid() || !nulls.peek()?.is_null() {
            return Ok(());
        }
        let is_static_field =
            matches!(source, Some(BugAnnotation::Field(field)) if field.is_static);
        let priority = if is_static || is_static_field { LOW_PRIORITY } else { NORMAL_PRIORITY };
        let kind = if is_static { "DMI_DOH" } else { "EC_NULL_ARG" };
        let mut bug = self.method.method_gen_bug(kind, priority, &self.analyses.cfg);
        if is_static {
            let called = self.method.class.called_method(called, true);
            let role = MethodAnnotation::DEFAULT_ROLE;
            bug.annotations.push(BugAnnotation::Method(MethodAnnotation { role, ..called }));
            let advice = "Use \"== null\" to check for a value being null";
            bug.annotations.push(BugAnnotation::string(advice));
        }
        self.accumulate(bug, at);
        Ok(())
    }

    fn remember_equals(&mut self, at: Location, operands: &[Type; 2]) {
        let pc = self.analyses.cfg.code.position(at.handle);
        for kind in operands {
            let first = self.equal_calls.entry(kind.descriptor()).or_insert(pc);
            *first = pc.min(*first);
        }
    }
}
