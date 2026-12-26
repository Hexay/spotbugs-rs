//! What a detector is to the execution plan, and what it can do during one of its passes.

use super::context::{ClassContext, Shared};
use super::registry::DETECTORS;
use crate::bugs::BugReporter;
use crate::classfile::reader::Result;
use crate::dataflow::Effort;

/// A ported detector: one that produces the same output as the original.
pub struct Detector {
    pub name: &'static str,
    role: Role,
    start: Start,
}

#[derive(PartialEq, Eq)]
enum Role {
    Reporting,
    /// A `FirstPassDetector`, which can report as well.
    FirstPass,
    NonReporting,
    /// An `InterproceduralFirstPassDetector`, which is also non-reporting.
    Interprocedural,
    /// A `TrainingDetector`
    Training,
}

pub type Visit = fn(&ClassContext, &mut BugReporter) -> Result<()>;
pub type VisitWith<S> = fn(&mut S, &ClassContext, &mut BugReporter) -> Result<()>;

enum Start {
    Stateless(Visit),
    Stateful(fn() -> Box<dyn Visitor>),
}

/// A detector during its pass over the classes of a program.
pub trait Visitor {
    /// What the constructor of the detector does to the analysis context. All detectors of a pass
    /// are created before its first class.
    fn prepare(&mut self, _shared: &mut Shared) {}

    fn visit(&mut self, class: &ClassContext, bugs: &mut BugReporter) -> Result<()>;

    /// `Detector.report`, after the last class of the pass.
    fn finish(self: Box<Self>, _shared: &mut Shared, _bugs: &mut BugReporter) {}
}

struct Remembering<S, F> {
    state: S,
    visit: VisitWith<S>,
    finish: F,
}

impl Detector {
    pub fn by_name(name: &str) -> Option<&'static Self> {
        DETECTORS.iter().find(|detector| detector.name == name)
    }

    /// Whether the detector depends on the results of the first pass.
    pub fn is_reporting(&self) -> bool {
        self.role == Role::Reporting
    }

    /// `FirstPassDetector`
    pub fn is_first_pass(&self) -> bool {
        matches!(self.role, Role::FirstPass | Role::NonReporting | Role::Interprocedural)
    }

    /// Training replaces the search for bugs.
    pub fn runs_with(&self, effort: Effort, is_training: bool) -> bool {
        match self.role {
            Role::Training => is_training,
            Role::Reporting => !is_training,
            Role::Interprocedural => effort.is_interprocedural(),
            Role::FirstPass | Role::NonReporting => true,
        }
    }

    /// The original loses track of the other first-pass detectors in its adapter for detectors.
    pub fn sees_huge_classes(&self) -> bool {
        matches!(self.role, Role::NonReporting | Role::Interprocedural)
    }

    pub fn start(&self) -> Box<dyn Visitor> {
        match self.start {
            Start::Stateless(visit) => Box::new(visit),
            Start::Stateful(start) => start(),
        }
    }
}

pub const fn reporting(name: &'static str, visit: Visit) -> Detector {
    Detector { name, role: Role::Reporting, start: Start::Stateless(visit) }
}

/// Remembers something from one class to the next, on purpose or by accident.
pub const fn stateful(name: &'static str, start: fn() -> Box<dyn Visitor>) -> Detector {
    Detector { name, role: Role::Reporting, start: Start::Stateful(start) }
}

/// For a `FirstPassDetector` that is not a `NonReportingDetector`.
pub const fn first_pass(name: &'static str, start: fn() -> Box<dyn Visitor>) -> Detector {
    Detector { name, role: Role::FirstPass, start: Start::Stateful(start) }
}

pub const fn non_reporting(name: &'static str, start: fn() -> Box<dyn Visitor>) -> Detector {
    Detector { name, role: Role::NonReporting, start: Start::Stateful(start) }
}

pub const fn interprocedural(name: &'static str, visit: Visit) -> Detector {
    Detector { name, role: Role::Interprocedural, start: Start::Stateless(visit) }
}

pub const fn training(name: &'static str, start: fn() -> Box<dyn Visitor>) -> Detector {
    Detector { name, role: Role::Training, start: Start::Stateful(start) }
}

pub fn remembering<S: Default + 'static>(visit: VisitWith<S>) -> Box<dyn Visitor> {
    finishing(visit, |_, _, _| {})
}

/// For a detector that is only there because others are ordered after it.
pub fn idle() -> Box<dyn Visitor> {
    remembering::<()>(|_, _, _| Ok(()))
}

/// For a detector that reports at least some of its bugs after the last class.
pub fn collecting<S: Default + 'static>(
    visit: VisitWith<S>,
    report: fn(&mut S, &Shared, &mut BugReporter),
) -> Box<dyn Visitor> {
    finishing(visit, move |mut state, shared, bugs| report(&mut state, shared, bugs))
}

/// For a detector that leaves what it found to those of later passes.
pub fn noting<S: Default + 'static>(
    visit: VisitWith<S>,
    store: fn(S, &mut Shared),
) -> Box<dyn Visitor> {
    finishing(visit, move |state, shared, _| store(state, shared))
}

fn finishing<S: Default + 'static>(
    visit: VisitWith<S>,
    finish: impl FnOnce(S, &mut Shared, &mut BugReporter) + 'static,
) -> Box<dyn Visitor> {
    Box::new(Remembering { state: S::default(), visit, finish })
}

impl Visitor for Visit {
    fn visit(&mut self, class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
        self(class, bugs)
    }
}

impl<S, F: FnOnce(S, &mut Shared, &mut BugReporter)> Visitor for Remembering<S, F> {
    fn visit(&mut self, class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
        (self.visit)(&mut self.state, class, bugs)
    }

    fn finish(self: Box<Self>, shared: &mut Shared, bugs: &mut BugReporter) {
        (self.finish)(self.state, shared, bugs);
    }
}
