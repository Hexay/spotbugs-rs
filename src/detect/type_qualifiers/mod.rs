//! Port of `CheckTypeQualifiers`: values that do not have the type qualifier they need.

mod relevant;
mod report;

use std::collections::BTreeSet;
use std::rc::Rc;

use super::context::ClassContext;
use super::crashes::uncaught;
use super::method_context::MethodContext;
use crate::analysis::{methods_in_call_order, MethodFacts};
use crate::bugs::{BugReporter, HIGH_PRIORITY};
use crate::cfg::{EdgeId, Location};
use crate::classfile::{reader, MemberRef};
use crate::dataflow::{
    AnalysisError, FlowEndKind, FlowValue, MethodAnalyses, QualifiedMethod, QualifiedValues,
    QualifierDataflow, QualifierFacts, QualifierFlow, Result, ValueFrame, ValueNumber,
};
use crate::java::JavaHashMap;
use crate::nullness::annotated::of_parameter;
use crate::nullness::{Element, QualifierId, TypeQualifier, When};
pub use relevant::{note, RelevantQualifiers};
use report::{Conflict, Reporter};

const EQUALS: (&str, &str) = ("equals", "(Ljava/lang/Object;)Z");

#[derive(Default)]
pub struct State {
    /// Decided at the first class.
    is_needed: Option<bool>,
    facts: QualifierFacts,
}

pub fn visit(state: &mut State, class: &ClassContext, bugs: &mut BugReporter) -> reader::Result<()> {
    let qualifiers = &class.shared.nullness.qualifiers;
    // `@Nonnull` is always known.
    if !*state.is_needed.get_or_insert_with(|| qualifiers.known().len() > 1) {
        return Ok(());
    }
    for method in methods_in_call_order(class.class)? {
        let Some(code) = method.code() else { continue };
        let method = MethodContext { class, method, code };
        match analyze(&method, &mut state.facts, bugs) {
            // TODO: log the error.
            Err(AnalysisError::Failed(_)) => return Ok(()),
            other => {
                uncaught(other)?;
            }
        }
    }
    Ok(())
}

fn analyze(
    method: &MethodContext,
    facts: &mut QualifierFacts,
    bugs: &mut BugReporter,
) -> Result<()> {
    let analyses = method.analyses()?;
    if method.method.name.starts_with("access$") {
        return Ok(());
    }
    let relevant = relevant::relevant_to(&analyses, &method.class.shared.relevant_qualifiers);
    if relevant.is_empty() {
        return Ok(());
    }
    let subject = Rc::new(QualifiedMethod::new(&analyses, is_identity(method))?);
    for id in relevant {
        // TODO: log the error.
        let _ = check(method, &analyses, &subject, id, facts, bugs);
    }
    Ok(())
}

/// `XMethod.isIdentity`, which depends on the annotations of the first parameter only.
fn is_identity(method: &MethodContext) -> bool {
    let class = method.class.class;
    MethodFacts::of(class, method.method).is_identity
        && of_parameter(class, method.method, 0).is_empty()
}

struct Checker<'c, 'a> {
    subject: &'c QualifiedMethod<'a>,
    id: QualifierId,
    is_strict: bool,
    checks_strictly: bool,
    forward: Rc<QualifierDataflow<'a>>,
    backward: QualifierDataflow<'a>,
    report: Reporter<'c, 'a>,
}

/// `checkQualifier`
fn check<'a>(
    method: &MethodContext<'a>,
    analyses: &MethodAnalyses<'a>,
    subject: &Rc<QualifiedMethod<'a>>,
    id: QualifierId,
    facts: &mut QualifierFacts,
    bugs: &mut BugReporter,
) -> Result<()> {
    let forward = analyses.run_separately(QualifierFlow::forward(subject, id, facts)?)?;
    // TODO: log the error.
    let _ = facts.note_returned(subject, id, &forward);
    let forward = Rc::new(forward);
    let backward = analyses.run_separately(QualifierFlow::backward(&forward, id, facts)?)?;
    facts.note_parameters(subject, id, &backward);

    let qualifiers = &subject.knowledge.nullness.qualifiers;
    let qualifier: TypeQualifier = qualifiers.get(id).clone();
    let has_variants = !qualifiers.others(id).is_empty();
    let checker = Checker {
        subject,
        id,
        is_strict: qualifier.is_strict,
        checks_strictly: subject.checks_strictly(&qualifier),
        forward,
        backward,
        report: Reporter { method, analyses, qualifier, has_variants },
    };
    checker.check_locations(bugs)?;
    for edge in subject.cfg.edges() {
        checker.check_edge(edge, bugs)?;
    }
    checker.check_sources(bugs)
}

impl Checker<'_, '_> {
    fn check_locations(&self, bugs: &mut BugReporter) -> Result<()> {
        for at in self.subject.cfg.locations() {
            let forward = self.forward.at(at)?;
            // The end of the instruction in the direction of a backward analysis.
            let backward = self.backward.after(at)?;
            if forward.is_top || backward.is_top {
                continue;
            }
            let numbers = self.subject.numbers.at(at)?;
            self.check_conflicts([&forward, &backward], Some(at), Some((at, &numbers)), bugs);
            self.check_equality(&forward, at, &numbers, bugs)?;
        }
        Ok(())
    }

    fn check_edge(&self, edge: EdgeId, bugs: &mut BugReporter) -> Result<()> {
        let cfg = &self.subject.cfg;
        let forward = self.forward.on_edge(edge)?;
        let (source, target) = (cfg.edge(edge).source, cfg.edge(edge).target);
        let backward = self.backward.result(target);
        let start_of = |block| cfg.block(block).first().map(|handle| Location { handle, block });
        let start = start_of(target).or_else(|| {
            cfg.block(target).thrower?;
            start_of(cfg.next_or_removed(target)?)
        });
        let numbers = start.map(|at| self.subject.numbers.at(at)).transpose()?;
        let end = cfg.block(source).last().map(|handle| Location { handle, block: source });
        let observed = start.zip(numbers.as_ref());
        self.check_conflicts([&forward, backward], end.or(start), observed, bugs);
        Ok(())
    }

    /// `checkForConflictingValues`
    fn check_conflicts(
        &self,
        [forward, backward]: [&QualifiedValues; 2],
        reported_at: Option<Location>,
        observed: Option<(Location, &ValueFrame)>,
        bugs: &mut BugReporter,
    ) {
        // A value without a fact on one side has no conflict.
        if forward.is_empty() || backward.is_empty() {
            return;
        }
        let values: BTreeSet<_> = forward.values().chain(backward.values()).collect();
        let mut ordered: JavaHashMap<ValueNumber, ()> = JavaHashMap::new();
        ordered.extend(values.into_iter().map(|value| (value, ())));
        for value in ordered.keys() {
            let flows = [forward.get(*value), backward.get(*value)];
            if flows[0].conflicts(flows[1], self.checks_strictly) {
                let conflict =
                    Conflict { value: *value, facts: [forward, backward], flows, reported_at };
                self.report_conflict(&conflict, observed, bugs);
            }
        }
    }

    fn report_conflict(
        &self,
        conflict: &Conflict,
        observed: Option<(Location, &ValueFrame)>,
        bugs: &mut BugReporter,
    ) {
        if let Some(bug) = self.report.conflict(conflict, observed) {
            bugs.report(bug);
        }
    }

    /// `checkForEqualityTest`
    fn check_equality(
        &self,
        forward: &QualifiedValues,
        at: Location,
        numbers: &ValueFrame,
        bugs: &mut BugReporter,
    ) -> Result<()> {
        let instruction = self.subject.cfg.code.instruction(at.handle);
        let is_equals = |called: MemberRef| (called.name, called.descriptor) == EQUALS;
        let is_test = instruction.consumed() == 2
            && (instruction.is_if() || instruction.reference().is_some_and(is_equals));
        if !is_test {
            return Ok(());
        }
        let mut compared = [ValueNumber { number: 0, flags: 0 }; 2];
        for (depth, value) in compared.iter_mut().enumerate() {
            *value = *numbers.frame.stack_value(depth)?;
            if value.has_flag(ValueNumber::CONSTANT_VALUE) {
                return Ok(());
            }
        }
        let [top, next] = compared.map(|value| forward.get(value));
        if top.conflicts(next, self.checks_strictly) {
            let kind = "TQ_COMPARING_VALUES_WITH_INCOMPATIBLE_TYPE_QUALIFIERS";
            let ends = compared.iter().flat_map(|value| forward.ends(*value));
            let mut bug = self.report.bug(kind, HIGH_PRIORITY, ends);
            self.report.add_compared(at, &mut bug);
            bugs.report(bug);
        }
        Ok(())
    }

    /// `checkValueSources`
    fn check_sources(&self, bugs: &mut BugReporter) -> Result<()> {
        for at in self.subject.cfg.locations() {
            for source in self.forward.analysis.ends_at(at) {
                let value = source.value;
                let backward = self.backward.at(at)?;
                let needed = backward.get(value);
                if needed.certain().is_none() {
                    continue;
                }
                let forward = self.forward.after(at)?;
                let known = forward.get(value);
                if known.conflicts(needed, self.checks_strictly) {
                    continue;
                }
                let sink = if needed == FlowValue::Never { "NEVER" } else { "ALWAYS" };
                let origin = if needed.excludes(source.when, self.checks_strictly) {
                    "MAYBE"
                } else if source.when != When::Unknown {
                    continue;
                } else if let FlowEndKind::Parameter { index, .. } = source.kind {
                    if !self.is_explicitly_unknown(index) {
                        continue;
                    }
                    "EXPLICIT_UNKNOWN"
                } else if self.is_strict {
                    let conflict = Conflict {
                        value,
                        facts: [&forward, &backward],
                        flows: [known, needed],
                        reported_at: Some(at),
                    };
                    self.report_conflict(&conflict, None, bugs);
                    continue;
                } else {
                    continue;
                };
                let kind = format!("TQ_{origin}_SOURCE_VALUE_REACHES_{sink}_SINK");
                bugs.report(self.report.source(&kind, source, &backward, needed));
            }
        }
        Ok(())
    }

    fn is_explicitly_unknown(&self, parameter: usize) -> bool {
        let parameter = Element::Parameter((*self.subject.id).clone(), parameter);
        let nullness = self.subject.knowledge.nullness();
        nullness.direct(self.id, &parameter) == Some(When::Unknown)
    }
}
