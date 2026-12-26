//! Decides what to report about a cast or `instanceof` by the two types.

use std::ops::ControlFlow;

use super::doubtful::DoubtfulCast;
use super::operand::{class_names, Check, InstanceChecks, Relation, Verdict};
use crate::bugs::{
    BugAccumulator, BugAnnotation, BugInstance, BugReporter, HIGH_PRIORITY, LOW_PRIORITY,
    NORMAL_PRIORITY,
};
use crate::cfg::Location;
use crate::dataflow::{MethodAnalyses, Result, Typed, ValueNumber};
use crate::detect::context::ACC_STATIC;
use crate::detect::method_context::MethodContext;
use crate::types::Type;

pub struct Cast<'c> {
    pub at: Location,
    pub operand: &'c Typed,
    pub target: Type,
    /// Not `instanceof`.
    pub is_checked: bool,
    pub is_same: bool,
    /// Whether the compiler may have copied the instruction.
    pub is_split: bool,
    pub follows_generic_call: bool,
}

pub struct Judge<'m, 'a> {
    method: &'m MethodContext<'a>,
    analyses: &'m MethodAnalyses<'a>,
    checks: InstanceChecks,
    pub found: BugAccumulator,
}

impl Cast<'_> {
    fn impossible(&self) -> &'static str {
        if self.is_checked { "BC_IMPOSSIBLE_CAST" } else { "BC_IMPOSSIBLE_INSTANCEOF" }
    }

    /// Whether the value to cast is the result of `Collection.toArray()`.
    fn is_of_to_array(&self, source: Option<&BugAnnotation>) -> bool {
        const OBJECTS: &str = "[Ljava/lang/Object;";
        let Some(BugAnnotation::Method(source)) = source.filter(|_| self.is_checked) else {
            return false;
        };
        source.name == "toArray"
            && source.signature.strip_prefix("()") == Some(OBJECTS)
            && self.operand.kind.descriptor() == OBJECTS
    }
}

impl<'m, 'a> Judge<'m, 'a> {
    pub fn new(method: &'m MethodContext<'a>, analyses: &'m MethodAnalyses<'a>) -> Self {
        let (checks, found) = (InstanceChecks::default(), BugAccumulator::default());
        Self { method, analyses, checks, found }
    }

    fn bug(&self, cast: &Cast, pattern: &str, priority: i32) -> BugInstance {
        let mut bug = self.method.method_gen_bug(pattern, priority, &self.analyses.cfg);
        let types = self.method.class.found_and_expected_types(&cast.operand.kind, &cast.target);
        bug.annotations.extend(types);
        bug
    }

    /// Breaks if the original gives up on the method.
    pub fn see(&mut self, cast: &Cast, bugs: &mut BugReporter) -> Result<ControlFlow<()>> {
        const NEXT: ControlFlow<()> = ControlFlow::Continue(());
        let (method, shared) = (self.method, self.method.class.shared);
        let is_exact = cast.operand.is_exact;
        let line = method.source_line_of(&self.analyses.cfg, cast.at);
        let (operand, target) = match class_names(&cast.operand.kind, &cast.target) {
            Ok(names) => names,
            Err(Verdict::Unknown) => return Ok(NEXT),
            Err(Verdict::Impossible) => {
                let target = cast.target.descriptor();
                let is_throwable = target.ends_with("Error;") || target.ends_with("Exception;");
                let is_doubtful = cast.is_split && is_throwable;
                let priority = if is_doubtful { LOW_PRIORITY } else { HIGH_PRIORITY };
                if !cast.is_same {
                    let mut bug = self.bug(cast, cast.impossible(), priority);
                    bug.annotations.push(BugAnnotation::SourceLine(line));
                    bugs.report(bug);
                }
                return Ok(NEXT);
            }
        };
        if !is_exact && operand == "java/lang/Object" {
            return Ok(NEXT);
        }
        let numbers = self.analyses.value_numbers()?.at(cast.at)?;
        let value = *numbers.frame.peek()?;
        let cfg = &self.analyses.cfg;
        let value_source = method.annotation_of_value(cfg, cast.at, value, &numbers);
        // TODO: report bytecode that the stack simulation cannot follow.
        let source = method.top_value_source(self.analyses, cast.at).ok().flatten();
        let report_impossible = |pattern, priority, bugs: &mut BugReporter| {
            let mut bug = self.bug(cast, pattern, priority);
            let is_new = |source: &&BugAnnotation| {
                !value_source.as_ref().is_some_and(|known| known.is_equal(source))
            };
            let sources = value_source.iter().chain(source.iter().filter(is_new)).cloned();
            bug.annotations.extend(sources);
            bug.annotations.push(BugAnnotation::SourceLine(line.clone()));
            bugs.report(bug);
        };
        let is_of_to_array = cast.is_of_to_array(source.as_ref());
        let relation = Relation::of(shared, &operand, &target, is_exact, cast.is_same);
        let Ok(relation) = relation else {
            if is_of_to_array {
                report_impossible("BC_IMPOSSIBLE_DOWNCAST_OF_TOARRAY", HIGH_PRIORITY, bugs);
            }
            return Ok(NEXT);
        };
        if relation.is_upcast || cast.is_same {
            if !cast.is_checked {
                let bug = self.bug(cast, "BC_VACUOUS_INSTANCEOF", NORMAL_PRIORITY);
                self.found.add(bug, line, bugs);
            }
            return Ok(NEXT);
        }
        if is_exact || !relation.is_downcast && relation.is_complete() {
            let pattern = match cast.is_checked && relation.is_downcast {
                true if is_of_to_array => "BC_IMPOSSIBLE_DOWNCAST_OF_TOARRAY",
                true => "BC_IMPOSSIBLE_DOWNCAST",
                false => cast.impossible(),
            };
            let priority = if cast.is_checked { HIGH_PRIORITY } else { NORMAL_PRIORITY };
            report_impossible(pattern, priority, bugs);
        }
        if !cast.is_checked {
            if let Some(source) = &value_source {
                self.checks.add(source, &target);
            }
            return Ok(NEXT);
        }
        if is_exact
            || !relation.is_downcast && relation.is_complete()
            || relation.likelihood >= 0.9
            || value.has_flag(ValueNumber::ARRAY_VALUE)
        {
            return Ok(NEXT);
        }
        let doubtful = DoubtfulCast {
            method,
            relation: &relation,
            check: value_source.as_ref().map_or(Check::None, |v| self.checks.of(v, &target)),
            source: source.as_ref(),
            is_parameter: self.is_parameter(value)?,
            is_returned: value.has_flag(ValueNumber::RETURN_VALUE),
            follows_generic_call: cast.follows_generic_call,
        };
        let Some(mut priority) = doubtful.priority() else { return Ok(NEXT) };
        let pc = cfg.code.position(cast.at.handle);
        match method.try_block_size("java/lang/ClassCastException", pc) {
            Some(size) if size < 15 => return Ok(ControlFlow::Break(())),
            Some(size) if size < 25 => priority += 1,
            _ => {}
        }
        if priority <= LOW_PRIORITY {
            let mut bug = self.bug(cast, doubtful.pattern(value_source.as_ref()), priority);
            bug.annotations.extend(value_source);
            self.found.add(bug, line, bugs);
        }
        Ok(NEXT)
    }

    fn is_parameter(&self, value: ValueNumber) -> Result<bool> {
        let numbering = &self.analyses.value_numbers()?.analysis;
        let first = usize::from(self.method.method.access & ACC_STATIC == 0);
        let locals = first..self.analyses.cfg.code.max_locals;
        Ok(locals.into_iter().any(|local| numbering.entry_value(local) == value))
    }
}
