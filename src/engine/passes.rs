//! Port of `FindBugs2.analyzeApplication`.

use std::io;

use super::failures::failure;
use super::unparsed::{find_failure, skipped_class};
use crate::analysis::{called_classes, sort_by_call_graph, Program};
use crate::bcel::Failure;
use crate::bugs::{BugInstance, BugReporter, NORMAL_PRIORITY};
use crate::classfile::{self, reader::ParseError};
use crate::cli::Stop;
use crate::detect::{ClassContext, Detector, Shared, Visitor};
use crate::java::{self, JavaException};
use crate::plan::{Pass, Plan};
use crate::project::SourceFinder;
use crate::report::{
    Dispatcher, Progress, Selection, DETECTOR_CALLERS, EXECUTE_CALLERS, MAIN_CALLERS,
};

const OBLIGATION_POLICY: &str = "BuildObligationPolicyDatabase";

/// `AnalysisContext.isTooBig`
const MAX_CLASS_SIZE: usize = 1_000_000;
const MAX_METHODS: usize = 1000;

pub struct Analysis<'a> {
    pub program: &'a Program,
    pub plan: Plan,
    pub selection: &'a Selection,
    pub sources: &'a SourceFinder,
    pub dispatcher: &'a mut Dispatcher,
    pub progress: &'a mut Progress,
    pub reporter: BugReporter,
}

struct Running {
    name: &'static str,
    sees_huge_classes: bool,
    is_forced: bool,
    visitor: Box<dyn Visitor>,
}

impl Analysis<'_> {
    /// The first of several passes also visits the classes that the application refers to.
    pub fn run(&mut self, shared: &mut Shared) -> Result<(), Stop> {
        let app_classes = class_order(self.program).map_err(failure)?;
        let passes = std::mem::take(&mut self.plan.passes);
        let has_obligations = passes
            .iter()
            .flatten()
            .any(|detector| detector.name == OBLIGATION_POLICY);
        shared.stack.members.has_obligations.set(has_obligations);
        self.progress.start_passes(passes.len());
        for (number, pass) in passes.iter().enumerate() {
            if number == 0 && passes.len() > 1 {
                let found: Vec<String> = self.program.found().cloned().collect();
                self.run_pass(pass, &found, false, shared)?;
            } else {
                self.run_pass(pass, &app_classes, true, shared)?;
            }
        }
        self.reporter.finish();
        self.dispatch()
    }

    fn run_pass(
        &mut self,
        pass: &Pass,
        classes: &[String],
        is_screened: bool,
        shared: &mut Shared,
    ) -> Result<(), Stop> {
        let start = |detector: &&'static Detector| Running {
            name: detector.name,
            sees_huge_classes: detector.sees_huge_classes(),
            is_forced: self.plan.is_forced(detector),
            visitor: detector.start(),
        };
        let mut detectors: Vec<Running> = pass.iter().map(start).collect();
        shared.stack.forget_jumps();
        for detector in &mut detectors {
            detector.visitor.prepare(shared);
        }
        self.progress.start_pass(classes.len()).map_err(|e| {
            let e = e.called_by(&["edu.umd.cs.findbugs.FindBugs2.execute(FindBugs2.java:309)"]);
            Stop::Uncaught(e.called_by(&EXECUTE_CALLERS))
        })?;
        for name in classes {
            if is_screened && !self.selection.screener.matches(name) {
                continue;
            }
            self.visit(name, &mut detectors, shared)?;
            self.progress.finish_class();
        }
        for detector in detectors {
            self.select(&detector);
            detector.visitor.finish(shared, &mut self.reporter);
            self.dispatch()?;
        }
        self.progress.finish_pass();
        Ok(())
    }

    fn visit(
        &mut self,
        name: &str,
        detectors: &mut [Running],
        shared: &Shared,
    ) -> Result<(), Stop> {
        let Some(data) = self.program.path.class_bytes(name).map_err(failure)? else {
            return Ok(());
        };
        if let Some(failure) = find_failure(name, shared) {
            return self.skip_unparsed(name, &data, &failure, detectors, shared);
        }
        let class = classfile::parse(&data).map_err(|e| failure(format!("{name}: {e}")))?;
        let context = ClassContext::new(&class, shared);
        let is_huge = data.len() > MAX_CLASS_SIZE || class.methods.len() > MAX_METHODS;
        if is_huge && self.program.path.is_app_class(name) {
            self.report_skipped(context.bug("SKIPPED_CLASS_TOO_BIG", NORMAL_PRIORITY))?;
        }
        shared.classes.problems.enter_class(self.program.path.is_app_class(name));
        for detector in detectors {
            if is_huge && !detector.sees_huge_classes {
                continue;
            }
            self.select(detector);
            match java::catch(|| detector.visitor.visit(&context, &mut self.reporter)) {
                Err(e) => log_failure(name, detector, e, shared),
                Ok(Err(ParseError::Thrown(e))) => {
                    let e = e.called_by(&DETECTOR_CALLERS);
                    let e = e.called_by(&EXECUTE_CALLERS).called_by(&MAIN_CALLERS);
                    log_failure(name, detector, e, shared);
                }
                // TODO: the exceptions of the original at invalid instructions and constants.
                Ok(Err(e)) => {
                    let e = JavaException::new("java.lang.RuntimeException", &e.to_string(), &[]);
                    log_failure(name, detector, e, shared);
                }
                Ok(Ok(())) => {}
            }
            self.dispatch()?;
        }
        shared.classes.problems.leave_class();
        Ok(())
    }

    /// Fails if a report needs the class at once.
    fn skip_unparsed(
        &mut self,
        name: &str,
        data: &[u8],
        failure: &Failure,
        detectors: &[Running],
        shared: &Shared,
    ) -> Result<(), Stop> {
        if self.program.path.is_app_class(name) {
            if !failure.is_io_error {
                let exception = failure.exception.clone().without_callers(&MAIN_CALLERS);
                self.dispatcher.unreadable = Some((name.replace('/', "."), exception));
            }
            self.report_skipped(skipped_class(name, data))?;
        }
        // TODO: the obligation policy gets by with what ASM reads, so it sees the class.
        let fails =
            |detector: &&Running| detector.sees_huge_classes && detector.name != OBLIGATION_POLICY;
        for detector in detectors.iter().filter(fails) {
            log_failure(name, detector, failure.exception.clone(), shared);
        }
        Ok(())
    }

    fn report_skipped(&mut self, bug: BugInstance) -> Result<(), Stop> {
        (self.reporter.detector, self.reporter.is_forced) = (None, false);
        self.reporter.report(bug);
        self.dispatch()
    }

    fn select(&mut self, detector: &Running) {
        self.reporter.detector = Some(detector.name);
        self.reporter.is_forced = detector.is_forced;
    }

    fn dispatch(&mut self) -> Result<(), Stop> {
        for bug in self.reporter.take() {
            let is_app = |name: &str| self.program.path.is_app_class(name);
            if let Some(bug) = self.selection.select(bug, self.sources, is_app) {
                self.dispatcher.report(bug, self.sources).map_err(failure)?;
                if let Some(exception) = self.dispatcher.escaped.take() {
                    return Err(Stop::Uncaught(exception));
                }
            }
        }
        Ok(())
    }
}

/// `logRecoverableException`
fn log_failure(name: &str, detector: &Running, exception: JavaException, shared: &Shared) {
    let class = name.replace('/', ".");
    let detector = detector.name;
    let message =
        format!("Exception analyzing {class} using detector edu.umd.cs.findbugs.detect.{detector}");
    shared.classes.problems.log_exception(message, exception);
}

// TODO: the calls of a class that only ASM can read.
fn class_order(program: &Program) -> io::Result<Vec<String>> {
    sort_by_call_graph(program.path.app_classes(), |name| {
        let class = program.path.class_bytes(name)?.and_then(|data| classfile::parse(&data).ok());
        Ok(class.and_then(|class| called_classes(&class).ok()).unwrap_or_default())
    })
}
