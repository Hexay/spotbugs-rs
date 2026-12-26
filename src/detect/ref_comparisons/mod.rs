//! Port of `FindRefComparison`: strings and wrapper objects compared with `==`, and `equals`
//! between objects that cannot be equal.

mod equal_calls;
mod identity;

use std::collections::HashMap;

use super::context::{dotted_type, ClassContext};
use super::data_mining::add_place_properties;
use super::method_context::MethodContext;
use super::test_cases::is_likely_test;
use crate::bugs::{
    warning_properties, BugAccumulator, BugAnnotation, BugInstance, BugReporter, SourceLine,
    WarningProperties,
};
use crate::cfg::Location;
use crate::classfile::instructions::op;
use crate::classfile::{reader, MemberRef};
use crate::dataflow::{AnalysisError, Dataflow, MethodAnalyses, Result, TypeFrame, TypeFrames};
use crate::types::Type;

warning_properties! { "edu.umd.cs.findbugs.detect.RefComparisonWarningProperty";
    SAW_CALL_TO_EQUALS "SAW_CALL_TO_EQUALS" AtMostLow
    COMPARE_IN_TEST_CASE "COMPARE_IN_TEST_CASE" AtMostLow
    COMPARE_STATIC_STRINGS "COMPARE_STATIC_STRINGS" None
    DYNAMIC_AND_UNKNOWN "DYNAMIC_AND_UNKNOWN" Raise
    STRING_PARAMETER_IN_PUBLIC_METHOD "STATIC_AND_PARAMETER_IN_PUBLIC_METHOD" Raise
    STRING_PARAMETER "STATIC_AND_PARAMETER" None
    STATIC_AND_UNKNOWN "STATIC_AND_UNKNOWN" Lower
    EMPTY_AND_UNKNOWN "EMPTY_AND_UNKNOWN" None
    SAW_INTERN "SAW_INTERN" Lower
}

const PRESCREENED: [u8; 6] = [
    op::IF_ACMPEQ,
    op::IF_ACMPNE,
    op::INVOKEVIRTUAL,
    op::INVOKESPECIAL,
    op::INVOKESTATIC,
    op::INVOKEINTERFACE,
];

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> reader::Result<()> {
    for method in class.methods_with_code() {
        if !method.has_opcode(&PRESCREENED) || is_lombok_with(&method) {
            continue;
        }
        let Ok(analyses) = method.analyses() else { continue };
        let Ok(types) = analyses.traced_types() else { continue };
        let mut search = Search {
            method: &method,
            analyses: &analyses,
            types: &types,
            bugs,
            found: BugAccumulator::default(),
            equal_calls: HashMap::new(),
            strings: Vec::new(),
            others: Vec::new(),
        };
        // The original ignores errors here, but keeps what it found before.
        if search.run().is_ok() {
            search.add_comparisons();
        }
        search.found.report(bugs);
    }
    Ok(())
}

/// The `==` in methods generated for `@With` is intended.
fn is_lombok_with(method: &MethodContext) -> bool {
    let annotations = method.class.java_annotations(&method.method.attributes);
    method.method.name.starts_with("with")
        && annotations.iter().any(|annotation| dotted_type(annotation) == "lombok.Generated")
}

/// A comparison with `==`, which later calls of `equals` can make less suspicious.
struct Comparison {
    bug: BugInstance,
    line: SourceLine,
    at: Location,
    pc: i32,
    properties: WarningProperties,
}

struct Search<'s, 'a> {
    method: &'s MethodContext<'a>,
    analyses: &'s MethodAnalyses<'a>,
    types: &'s Dataflow<TypeFrames<'a>>,
    bugs: &'s mut BugReporter,
    found: BugAccumulator,
    /// Where values of a type are first compared with `equals`, by descriptor.
    equal_calls: HashMap<String, i32>,
    strings: Vec<Comparison>,
    others: Vec<Comparison>,
}

impl Search<'_, '_> {
    fn run(&mut self) -> Result<()> {
        let cfg = &self.analyses.cfg;
        let code = &cfg.code;
        for at in cfg.locations() {
            let instruction = code.instruction(at.handle);
            if matches!(instruction.opcode, op::IF_ACMPEQ | op::IF_ACMPNE) {
                self.check_identity(at, false)?;
                continue;
            }
            let Some(called) = instruction.member().filter(|_| instruction.is_call()) else {
                continue;
            };
            let called = (**called).as_ref();
            let is_static = instruction.opcode == op::INVOKESTATIC;
            match (called.name, called.descriptor) {
                ("assertSame", "(Ljava/lang/Object;Ljava/lang/Object;)V") => {
                    self.check_identity(at, true)?;
                }
                ("assertFalse", "(Z)V") => {
                    let previous = code.previous(at.handle).map(|handle| code.position(handle));
                    let last = self.found.last_line().map(|line| line.bytecode.1);
                    if last.is_some() && last == previous {
                        self.found.forget_last();
                    }
                }
                _ if compares_objects(called, is_static) => self.check_equals(at, called)?,
                _ => {}
            }
        }
        Ok(())
    }

    /// The types of the two values on top of the stack.
    fn operands(&self, at: Location) -> Result<[Type; 2]> {
        let frame: TypeFrame = self.types.at(at)?;
        if frame.stack_depth() < 2 {
            return Err(AnalysisError::Failed("Stack underflow".to_owned()));
        }
        Ok([frame.stack_value(1)?.kind.clone(), frame.stack_value(0)?.kind.clone()])
    }

    fn line(&self, at: Location) -> SourceLine {
        self.method.source_line_of(&self.analyses.cfg, at)
    }

    fn sources(&self, at: Location) -> Vec<BugAnnotation> {
        self.method.top_two_sources(self.analyses, at).unwrap_or_default()
    }

    /// With the types of the operands and where these come from.
    fn mismatch(&self, kind: &str, priority: i32, at: Location, [a, b]: &[Type; 2]) -> BugInstance {
        let mut bug = self.method.method_gen_bug(kind, priority, &self.analyses.cfg);
        bug.annotations.extend(self.method.class.found_and_expected_types(b, a));
        bug.annotations.extend(self.sources(at));
        bug
    }

    fn accumulate(&mut self, bug: BugInstance, at: Location) {
        let line = self.line(at);
        self.found.add(bug, line, self.bugs);
    }

    fn add_comparisons(&mut self) {
        if self.strings.is_empty() && self.others.is_empty() {
            return;
        }
        let is_test = is_likely_test(self.method.class, self.method.method);
        let strings = std::mem::take(&mut self.strings);
        let others = std::mem::take(&mut self.others);
        for comparison in strings.into_iter().chain(others) {
            let is_checked_later = self.is_checked_later(&comparison);
            let Comparison { mut bug, line, mut properties, at, .. } = comparison;
            if is_checked_later {
                properties.add(SAW_CALL_TO_EQUALS);
            }
            if is_test {
                properties.add(COMPARE_IN_TEST_CASE);
            }
            add_place_properties(&mut properties, self.method, self.analyses, at);
            properties.decorate(&mut bug, self.method.class.shared.is_relaxed);
            self.found.add(bug, line, self.bugs);
        }
    }

    /// `mightBeLaterCheckedUsingEquals`
    fn is_checked_later(&self, comparison: &Comparison) -> bool {
        comparison.bug.annotations.iter().any(|annotation| match annotation {
            BugAnnotation::Type(kind) => {
                self.equal_calls.get(&kind.descriptor).is_some_and(|pc| *pc > comparison.pc)
            }
            _ => false,
        })
    }
}

/// Whether a method tells if its two arguments, or its object and its argument, are equal.
fn compares_objects(called: MemberRef, is_static: bool) -> bool {
    let MemberRef { class, name, descriptor } = called;
    let tells_equality = "(Ljava/lang/Object;Ljava/lang/Object;)Z";
    match (name, is_static) {
        ("equals", false) => descriptor == "(Ljava/lang/Object;)Z",
        ("equals", true) => class == "java/util/Objects" && descriptor == tells_equality,
        ("equal", true) => {
            class == "com/google/common/base/Objects" && descriptor == tells_equality
        }
        ("assertEquals", true) => descriptor == "(Ljava/lang/Object;Ljava/lang/Object;)V",
        _ => false,
    }
}
