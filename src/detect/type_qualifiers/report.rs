//! What the warnings of `CheckTypeQualifiers` say.

use std::rc::Rc;

use crate::bugs::{
    BugAnnotation, BugInstance, ClassAnnotation, IntAnnotation, LocalVariableAnnotation,
    SourceLine, StringAnnotation, NORMAL_PRIORITY,
};
use crate::cfg::{Loadable, Location};
use crate::dataflow::{
    FlowEnd, FlowEndKind, FlowValue, MethodAnalyses, QualifiedValues, ValueFrame, ValueNumber,
};
use crate::detect::method_context::MethodContext;
use crate::java::{double_to_string, float_to_string};
use crate::nullness::TypeQualifier;

pub struct Reporter<'c, 'a> {
    pub method: &'c MethodContext<'a>,
    pub analyses: &'c MethodAnalyses<'a>,
    pub qualifier: TypeQualifier,
    /// Whether the annotation also occurs with other values.
    pub has_variants: bool,
}

/// A value that does not have what is needed. Facts and flows are the forward and the backward one.
pub struct Conflict<'f> {
    pub value: ValueNumber,
    pub facts: [&'f QualifiedValues; 2],
    pub flows: [FlowValue; 2],
    pub reported_at: Option<Location>,
}

impl Reporter<'_, '_> {
    pub fn bug(
        &self,
        kind: &str,
        priority: i32,
        ends: impl IntoIterator<Item = Rc<FlowEnd>>,
    ) -> BugInstance {
        let mut bug = self.method.class.bug_in_method(kind, priority, self.method.method);
        let class = &self.qualifier.class;
        bug.annotations.push(if self.has_variants {
            let value = self.qualifier.value.as_deref().unwrap_or("null");
            let text = format!("@{}({value})", class.replace('/', "."));
            BugAnnotation::string_with_role(&text, StringAnnotation::TYPE_QUALIFIER_ROLE)
        } else {
            self.method.class.described_class(class, ClassAnnotation::TYPE_QUALIFIER_ROLE)
        });
        self.add_ends(ends, &mut bug);
        bug
    }

    fn add_ends(&self, ends: impl IntoIterator<Item = Rc<FlowEnd>>, bug: &mut BugInstance) {
        bug.annotations.extend(ends.into_iter().map(|end| self.describe(&end)));
    }

    /// `annotateWarningWithSourceSinkInfo`
    fn describe(&self, end: &FlowEnd) -> BugAnnotation {
        match &end.kind {
            FlowEndKind::Parameter { local, .. } => {
                let variable = self.method.local_variable(*local as i32, 0, 0);
                BugAnnotation::LocalVariable(with_role(
                    variable,
                    LocalVariableAnnotation::PARAMETER_VALUE_SOURCE_NAMED_ROLE,
                    LocalVariableAnnotation::PARAMETER_VALUE_SOURCE_ROLE,
                ))
            }
            FlowEndKind::Constant(constant) => describe_constant(constant.as_ref()),
            FlowEndKind::Returned | FlowEndKind::FieldLoad => {
                self.line(end.at, SourceLine::VALUE_SOURCE_ROLE)
            }
            _ => self.line(end.at, SourceLine::DEFAULT_ROLE),
        }
    }

    fn line(&self, at: Location, role: &'static str) -> BugAnnotation {
        let line = self.method.source_line_of(&self.analyses.cfg, at);
        BugAnnotation::SourceLine(SourceLine { role, ..line })
    }

    /// `emitDataflowWarning`. `observed` is where the value is in the frame.
    pub fn conflict(
        &self,
        conflict: &Conflict,
        observed: Option<(Location, &ValueFrame)>,
    ) -> Option<BugInstance> {
        let Conflict { value, facts: [forward, backward], flows, reported_at } = conflict;
        let kind = match flows {
            [FlowValue::Unknown, _] if self.qualifier.is_strict => {
                "TQ_UNKNOWN_VALUE_USED_WHERE_ALWAYS_STRICTLY_REQUIRED"
            }
            [_, FlowValue::Never] => "TQ_ALWAYS_VALUE_USED_WHERE_NEVER_REQUIRED",
            _ => "TQ_NEVER_VALUE_USED_WHERE_ALWAYS_REQUIRED",
        };
        let sources = forward.ends_with(*value, flows[0] == FlowValue::Always);
        let sinks = backward.ends_with(*value, flows[1] == FlowValue::Always);
        // TODO: log an error if there is no sink.
        let sink = sinks.first()?.at;
        let mut bug = self.bug(kind, NORMAL_PRIORITY, sources);
        if let Some((at, numbers)) = observed {
            let cfg = &self.analyses.cfg;
            let local = self.method.local_with_value(cfg, at, *value, &numbers.frame);
            let primary = bug.annotations.iter().find_map(|annotation| match annotation {
                BugAnnotation::LocalVariable(variable) => Some(variable.name.clone()),
                _ => None,
            });
            if let Some(local) = local.filter(|local| primary.as_ref() != Some(&local.name)) {
                bug.annotations.push(BugAnnotation::LocalVariable(with_role(
                    local,
                    LocalVariableAnnotation::VALUE_DOOMED_NAMED_ROLE,
                    LocalVariableAnnotation::VALUE_DOOMED_ROLE,
                )));
            }
            let doomed_at = reported_at.filter(|at| *at != sink);
            let line = doomed_at.map(|at| self.line(at, SourceLine::VALUE_DOOMED_ROLE));
            bug.annotations.extend(line);
        }
        self.add_ends(sinks, &mut bug);
        Some(bug)
    }

    /// `emitSourceWarning`
    pub fn source(
        &self,
        kind: &str,
        source: &Rc<FlowEnd>,
        backward: &QualifiedValues,
        needed: FlowValue,
    ) -> BugInstance {
        let sinks = backward.ends_with(source.value, needed == FlowValue::Always);
        self.bug(kind, NORMAL_PRIORITY, std::iter::once(source.clone()).chain(sinks))
    }

    /// Where two values are compared, and where they come from.
    pub fn add_compared(&self, at: Location, bug: &mut BugInstance) {
        bug.annotations.push(self.line(at, SourceLine::DEFAULT_ROLE));
        let sources = self.method.top_two_sources(self.analyses, at);
        bug.annotations.extend(sources.unwrap_or_default());
    }
}

fn with_role(
    variable: LocalVariableAnnotation,
    named: &'static str,
    unnamed: &'static str,
) -> LocalVariableAnnotation {
    let is_named = variable.role == LocalVariableAnnotation::NAMED_ROLE;
    LocalVariableAnnotation { role: if is_named { named } else { unnamed }, ..variable }
}

fn describe_constant(constant: Option<&Loadable>) -> BugAnnotation {
    let text = match constant {
        Some(Loadable::String(text)) => {
            return BugAnnotation::string_with_role(text, StringAnnotation::CONSTANT_ROLE);
        }
        Some(Loadable::Int(value)) => {
            let role = IntAnnotation::VALUE_ROLE;
            return BugAnnotation::Int(IntAnnotation { value: *value, role });
        }
        Some(Loadable::Long(value)) => value.to_string(),
        Some(Loadable::Float(bits)) => float_to_string(f32::from_bits(*bits)),
        Some(Loadable::Double(bits)) => double_to_string(f64::from_bits(*bits)),
        Some(Loadable::Class(name)) => name.replace('/', "."),
        Some(Loadable::Dynamic { .. } | Loadable::Unsupported) | None => "null".to_owned(),
    };
    BugAnnotation::string_with_role(&text, StringAnnotation::NONSTRING_CONSTANT_ROLE)
}
