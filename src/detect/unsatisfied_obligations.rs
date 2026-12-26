//! Port of `FindUnsatisfiedObligation`: streams and the like that are not closed on some path.

use super::context::{is_main_method, ClassContext};
use super::crashes::uncaught;
use super::method_context::MethodContext;
use crate::analysis::{methods_in_call_order, Action, Obligation, Obligations};
use crate::bugs::{
    BugAnnotation, BugInstance, BugReporter, IntAnnotation, SourceLine, StringAnnotation,
    NORMAL_PRIORITY, UNKNOWN_SOURCE_FILE,
};
use crate::cfg::{BlockId, Instruction, Location, ENTRY, EXIT};
use crate::classfile::descriptor::return_type;
use crate::classfile::instructions::op;
use crate::classfile::{reader, Constant};
use crate::dataflow::{
    AnalysisError, Dataflow, MethodAnalyses, OpenObligations, OpenState, Result,
};
use crate::java::JavaException;
use crate::nullness::annotated::of_parameter;
use crate::report::{DETECTOR_CALLERS, EXECUTE_CALLERS, MAIN_CALLERS};
use crate::types::Type;

const DETECTOR: &str = "edu.umd.cs.findbugs.detect.FindUnsatisfiedObligation";
const WILL_CLOSE: &str = "javax/annotation/WillClose";
const REFERENCE_ROLE: &str = "CLASS_REFTYPE";

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> reader::Result<()> {
    let Some(obligations) = &class.shared.obligations else { return Ok(()) };
    let Some(visit_line) = visit_line(class, obligations) else { return Ok(()) };
    for method in methods_in_call_order(class.class)? {
        let Some(code) = method.code() else { continue };
        match analyze(&MethodContext { class, method, code }, obligations, visit_line, bugs) {
            // TODO: log the error.
            Err(AnalysisError::Failed(_)) => return Ok(()),
            other => {
                uncaught(other)?;
            }
        }
    }
    Ok(())
}

/// The line of the original that visits a class with obligations, which depends on the constant that
/// mentions the first.
fn visit_line(class: &ClassContext, obligations: &Obligations) -> Option<u32> {
    let constants = &class.class.constants;
    constants.iter().find_map(|constant| {
        let (text, line) = match constant {
            Constant::NameAndType { descriptor, .. } => (constants.utf8(*descriptor), 139),
            Constant::Class(name) => (constants.utf8(*name), 145),
            _ => return None,
        };
        text.is_ok_and(|text| obligations.are_mentioned(text)).then_some(line)
    })
}

/// What the original logs if it cannot tell whether a class is an obligation itself.
fn hidden_supertype(visit_line: u32) -> JavaException {
    let visit = format!("{DETECTOR}.visitClass(FindUnsatisfiedObligation.java:{visit_line})");
    JavaException::new(
        "java.lang.ClassNotFoundException",
        "",
        &[
            "edu.umd.cs.findbugs.ba.ch.Subtypes2$SupertypeQueryResults.containsType(Subtypes2.java:109)",
            "edu.umd.cs.findbugs.ba.ch.Subtypes2.isSubtype0(Subtypes2.java:505)",
            "edu.umd.cs.findbugs.ba.ch.Subtypes2.isSubtype(Subtypes2.java:422)",
            &format!("{DETECTOR}$MethodChecker.reportWarning(FindUnsatisfiedObligation.java:328)"),
            &format!("{DETECTOR}$MethodChecker.analyzeMethod(FindUnsatisfiedObligation.java:278)"),
            &format!("{DETECTOR}.visitMethodCFG(FindUnsatisfiedObligation.java:159)"),
            "edu.umd.cs.findbugs.bcel.CFGDetector.visitClass(CFGDetector.java:84)",
            &visit,
        ],
    )
    .called_by(&DETECTOR_CALLERS)
    .called_by(&EXECUTE_CALLERS)
    .called_by(&MAIN_CALLERS)
}

struct Checker<'a> {
    method: &'a MethodContext<'a>,
    analyses: &'a MethodAnalyses<'a>,
    obligations: &'a Obligations,
    flow: Dataflow<OpenObligations<'a>>,
    visit_line: u32,
}

fn analyze(
    method: &MethodContext,
    obligations: &Obligations,
    visit_line: u32,
    bugs: &mut BugReporter,
) -> Result<()> {
    let analyses = method.analyses()?;
    let classes = &method.class.shared.classes;
    let taken_over: Vec<_> = obligations
        .of_parameters(classes, &method.method.descriptor)
        .into_iter()
        .enumerate()
        .filter_map(|(index, obligation)| {
            let annotations = of_parameter(method.class.class, method.method, index);
            obligation.filter(|_| annotations.contains_key(&WILL_CLOSE.to_owned()))
        })
        .collect();
    let flow = OpenObligations::new(&analyses, obligations, &taken_over)?;
    let flow = analyses.run_separately(flow)?;
    let checker = Checker { method, analyses: &analyses, obligations, flow, visit_line };
    let mut leaks: Vec<Option<&OpenState>> = vec![None; obligations.count()];
    let at_exit = checker.flow.result(EXIT);
    for state in &at_exit.all {
        for (obligation, leak) in leaks.iter_mut().enumerate() {
            if state.open.of(obligation) > 0 && checker.is_leaked(obligation, state) {
                *leak = Some(state);
            }
        }
    }
    // The original reports them in the order of identity hash codes.
    for (obligation, state) in leaks.iter().enumerate() {
        if let Some(state) = state.filter(|_| checker.is_reported(obligation)) {
            bugs.report(checker.report(obligation, state));
        }
    }
    Ok(())
}

impl Checker<'_> {
    fn locations(&self, path: &[BlockId]) -> Vec<Location> {
        let cfg = &self.analyses.cfg;
        let handles = |block: BlockId| {
            cfg.block(block).handles().map(move |handle| Location { handle, block })
        };
        path.iter().copied().flat_map(handles).collect()
    }

    /// `getAdjustedLeakCount`. The original also looks for obligations that turn into others, but
    /// a mistake in `balanced` keeps that from having an effect.
    fn is_leaked(&self, obligation: Obligation, state: &OpenState) -> bool {
        let mut leaks = i32::from(state.open.of(obligation));
        for at in self.locations(&state.path) {
            let instruction = self.analyses.cfg.code.instruction(at.handle);
            let is_analyzed = match instruction.opcode {
                op::PUTFIELD | op::PUTSTATIC | op::ARETURN => {
                    let stored = self.stores(at, obligation);
                    leaks -= i32::from(stored == Some(true));
                    stored.is_some()
                }
                op::INVOKEVIRTUAL..=op::INVOKEINTERFACE => self.knows_result(at, instruction, state),
                _ => true,
            };
            if !is_analyzed {
                return false;
            }
        }
        leaks > 0
    }

    /// Nothing if that cannot be told.
    fn stores(&self, at: Location, obligation: Obligation) -> Option<bool> {
        let frame = self.analyses.types().ok()?.at(at).ok()?;
        let stored = &frame.peek().ok()?.kind;
        let wanted = Type::of_class(self.obligations.name(obligation));
        let classes = &self.method.class.shared.classes;
        Some(stored.is_object() && classes.is_subtype_of(stored, &wanted).ok()?)
    }

    /// Whether the class of what a call returns or initializes is there, as far as it is needed.
    fn knows_result(&self, at: Location, call: &Instruction, state: &OpenState) -> bool {
        let Some(called) = call.member() else { return true };
        let produced = match called.name.as_str() {
            "<init>" => Type::of_constant(&called.class),
            _ => Type::from_descriptor(return_type(&called.descriptor)),
        };
        self.obligations.of_type(&self.method.class.shared.classes, &produced).is_ok()
            || !self.flow.at(at).is_ok_and(|states| {
                states.all.iter().filter(|s| state.path.starts_with(&s.path)).count() == 1
            })
    }

    fn is_reported(&self, obligation: Obligation) -> bool {
        let name = self.obligations.name(obligation);
        let is_exceptional = self.flow.result(EXIT).is_exceptional;
        let MethodContext { class, method, .. } = self.method;
        let is_harmless = is_exceptional || name.contains("InputStream") || name.contains("Reader");
        if is_main_method(method) && is_harmless {
            return false;
        }
        let own = Type::of_class(&class.class.name);
        let is_own = || class.shared.classes.is_subtype_of(&own, &Type::of_class(name));
        method.name != "<init>"
            || !is_own().unwrap_or_else(|_| {
                let problems = &class.shared.classes.problems;
                problems.log_exception("huh".to_owned(), hidden_supertype(self.visit_line));
                false
            })
    }

    fn report(&self, obligation: Obligation, state: &OpenState) -> BugInstance {
        let kind = match self.flow.result(EXIT).is_exceptional {
            true => "OBL_UNSATISFIED_OBLIGATION_EXCEPTION_EDGE",
            false => "OBL_UNSATISFIED_OBLIGATION",
        };
        let MethodContext { class, method, .. } = self.method;
        let mut bug = class.bug_in_method(kind, NORMAL_PRIORITY, method);
        let slashed = self.obligations.name(obligation).replace('.', "/");
        bug.annotations.push(class.described_class(&slashed, REFERENCE_ROLE));
        bug.annotations.push(BugAnnotation::Int(IntAnnotation {
            value: state.open.of(obligation).into(),
            role: IntAnnotation::OBLIGATIONS_REMAINING_ROLE,
        }));
        self.add_path(obligation, state, &mut bug);
        let open = state.open.describe(|id| {
            let name = self.obligations.name(id);
            name.rsplit('.').next().unwrap_or(name).to_owned()
        });
        bug.annotations.push(BugAnnotation::String(StringAnnotation {
            role: StringAnnotation::REMAINING_OBLIGATIONS_ROLE,
            ..StringAnnotation::from_raw(&open)
        }));
        bug
    }

    /// `reportPath`: the lines from where the first obligation of the kind is created.
    fn add_path(&self, obligation: Obligation, state: &OpenState, bug: &mut BugInstance) {
        let mut last = None;
        let mut is_created = false;
        let taken_over = self.flow.result(ENTRY).all.first();
        if state.path.contains(&ENTRY) && taken_over.is_some_and(|s| s.open.of(obligation) > 0) {
            let line = SourceLine {
                role: SourceLine::CREATED_BY_PARAMETER_ROLE,
                ..self.first_line_of_method()
            };
            last = Some(line.lines.0);
            bug.annotations.push(BugAnnotation::SourceLine(line));
            is_created = true;
        }
        for at in self.locations(&state.path) {
            let creates = self.flow.analysis.actions(at).contains(&Action::Add(obligation));
            if !is_created && !creates {
                continue;
            }
            let role = match creates {
                true => SourceLine::OBLIGATION_CREATED_ROLE,
                false => SourceLine::PATH_CONTINUES_ROLE,
            };
            let line = self.method.source_line_of(&self.analyses.cfg, at);
            let start = line.lines.0;
            if start > 0 && (creates || last != Some(start)) {
                bug.annotations.push(BugAnnotation::SourceLine(SourceLine { role, ..line }));
                last = Some(start);
                is_created |= creates;
            }
        }
    }

    /// `SourceLineAnnotation.forFirstLineOfMethod`
    fn first_line_of_method(&self) -> SourceLine {
        let class = self.method.class;
        let table = self.method.line_numbers().filter(|_| class.source_file != UNKNOWN_SOURCE_FILE);
        match table.and_then(|table| table.iter().min_by_key(|(_, line)| line)) {
            Some((pc, line)) => {
                let (pc, line) = (i32::from(*pc), i32::from(*line));
                class.source_line((line, line), (pc, pc))
            }
            None => class.unknown_line(),
        }
    }
}
