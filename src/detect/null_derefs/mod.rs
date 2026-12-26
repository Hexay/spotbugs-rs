//! Port of `FindNullDeref`: null where it must not be, and needless tests for null.

mod calls;
mod certain_derefs;
mod finder;
mod guaranteed;
mod properties;
mod redundant;

use std::cell::OnceCell;
use std::collections::HashSet;
use std::rc::Rc;

use super::context::{ClassContext, ACC_BRIDGE};
use super::crashes::{thrown_in, uncaught};
use super::data_mining::add_place_properties;
use super::method_context::MethodContext;
use crate::analysis::{methods_in_call_order, MemberId};
use crate::bugs::{
    BugAccumulator, BugAnnotation, BugInstance, BugReporter, LocalVariableAnnotation, SourceLine,
    WarningProperties, HIGH_PRIORITY, NORMAL_PRIORITY,
};
use crate::cfg::{BlockId, Cfg, Location};
use crate::classfile::annotations::ElementValue;
use crate::classfile::descriptor::return_type;
use crate::classfile::reader;
use crate::dataflow::{
    method_of, Dataflow, MethodAnalyses, NullValues, RequiredUse, RequiredUses, Result, ValueFrame,
    ValueNumber, ValueNumbering,
};
use crate::nullness::{Element, NullnessAnnotation};
use finder::{Findings, NullDeref};
use properties::*;

const FINDER: &str = "edu.umd.cs.findbugs.ba.npe.NullDerefAndRedundantComparisonFinder.<init>\
                      (NullDerefAndRedundantComparisonFinder.java:137)";

struct MethodSearch<'m, 'a> {
    method: &'m MethodContext<'a>,
    analyses: &'m MethodAnalyses<'a>,
    cfg: &'m Cfg,
    nulls: &'m Dataflow<NullValues<'a>>,
    numbers: &'m Dataflow<ValueNumbering<'a>>,
    id: Rc<MemberId>,
    repeated: HashSet<i32>,
    uses: OnceCell<RequiredUses>,
    found: BugAccumulator,
    bugs: &'m mut BugReporter,
}

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> reader::Result<()> {
    for member in methods_in_call_order(class.class)? {
        let Some(code) = member.code().filter(|_| member.access & ACC_BRIDGE == 0) else {
            continue;
        };
        let method = MethodContext { class, method: member, code };
        if !expects_null_pointer_exception(&method) {
            // TODO: log errors other than skipped methods.
            uncaught(search(&method, bugs))?;
        }
    }
    Ok(())
}

/// `@Test(expected = NullPointerException.class)`
fn expects_null_pointer_exception(method: &MethodContext) -> bool {
    let annotations = method.class.java_annotations(&method.method.attributes);
    let test = annotations.iter().find(|a| a.descriptor == "Lorg/junit/Test;");
    test.is_some_and(|test| {
        test.elements.iter().any(|(name, value)| {
            name == "expected"
                && *value == ElementValue::Class("Ljava/lang/NullPointerException;".to_owned())
        })
    })
}

fn search(method: &MethodContext, bugs: &mut BugReporter) -> Result<()> {
    let analyses = &method.analyses()?;
    let mut search = MethodSearch {
        method,
        analyses,
        cfg: &analyses.cfg,
        numbers: analyses.value_numbers()?,
        nulls: analyses.null_values()?,
        id: method_of(&analyses.cfg.code, analyses.knowledge()),
        repeated: method.repeated_lines().map_err(|e| {
            let callers = [("analyzeMethod", 280), ("visitClassContext", 215)];
            thrown_in(e.called_by(&[FINDER]), "FindNullDeref", &callers)
        })?,
        uses: OnceCell::new(),
        found: BugAccumulator::default(),
        bugs,
    };
    let findings = Findings::find(method, analyses, &search.repeated);
    for deref in &findings.derefs {
        search.report_deref(deref);
    }
    for deref in &findings.guaranteed {
        search.report_guaranteed(deref);
    }
    for branch in &findings.redundant {
        search.report_redundant(branch);
    }
    // TODO: log errors.
    let _ = search.examine_uses();
    search.found.report(search.bugs);
    Ok(())
}

impl MethodSearch<'_, '_> {
    fn position(&self, at: Location) -> i32 {
        self.cfg.code.position(at.handle)
    }

    /// `skipIfInsideCatchNull`
    fn is_test(&self) -> bool {
        let name = &self.method.method.name;
        self.method.class.class_name.contains("Test")
            || name.contains("test")
            || name.contains("Test")
    }

    /// `findPreviouslyDeadBlocks`
    fn was_dead(&self, block: BlockId) -> bool {
        self.numbers.start(block).frame.is_top()
    }

    fn must_not_return_null(&self) -> bool {
        let is_reference = return_type(&self.method.method.descriptor).starts_with(['L', '[']);
        let element = Element::Method((*self.id).clone());
        is_reference && self.annotation(&element) == Some(NullnessAnnotation::NonNull)
    }

    fn annotation(&self, element: &Element) -> Option<NullnessAnnotation> {
        self.analyses.knowledge().nullness().annotation(element)
    }

    /// Why a value must not be null where it is used.
    fn required_use(&self, at: Location, value: ValueNumber) -> Option<&RequiredUse> {
        let uses = self.uses.get_or_init(|| RequiredUses::find(self.analyses));
        uses.get(self.position(at), value, self.numbers)
    }

    fn variable(
        &self,
        at: Location,
        value: ValueNumber,
        frame: &ValueFrame,
    ) -> Option<BugAnnotation> {
        self.method.annotation_of_value(self.cfg, at, value, frame)
    }

    fn line(&self, at: Location, role: &'static str) -> SourceLine {
        SourceLine { role, ..self.method.source_line_of(self.cfg, at) }
    }

    fn accumulate(&mut self, bug: BugInstance, line: SourceLine) {
        self.found.add(bug, line, self.bugs);
    }

    /// `decorateWarning`
    fn decorate(&self, bug: &mut BugInstance, mut properties: WarningProperties, at: Location) {
        add_place_properties(&mut properties, self.method, self.analyses, at);
        properties.decorate(bug, self.method.class.shared.is_relaxed);
    }

    fn report(&mut self, mut bug: BugInstance, properties: WarningProperties, at: Location) {
        self.decorate(&mut bug, properties, at);
        self.bugs.report(bug);
    }

    /// `foundNullDeref`. The original also handles values that may be null, which never come.
    fn report_deref(&mut self, deref: &NullDeref) {
        let NullDeref { at, value, null, is_consistent } = *deref;
        if value.has_flag(ValueNumber::CLASS_OBJECT) {
            return;
        }
        let mut properties = WarningProperties::default();
        let is_on_exception_path = null.is_on_exception_path();
        if is_on_exception_path {
            properties.add(ON_EXCEPTION_PATH);
        }
        self.add_location_properties(&mut properties, &[at], is_consistent);
        let instruction = self.cfg.code.instruction(at.handle);
        let called = instruction.reference().filter(|_| instruction.is_call());
        let is_closing = called.is_some_and(|m| m.name == "close" && m.descriptor == "()V");
        if is_closing {
            properties.add(CLOSING_NULL);
        }
        let is_duplicated = self.is_duplicated(&mut properties, at, is_consistent);
        let pc = self.position(at);
        let is_caught = self.method.catches_null_indirectly(pc);
        if self.method.catches_null_explicitly(pc) || is_caught && self.is_test() {
            return;
        }
        let kind = if is_closing && !properties.contains(DEREFS_ARE_CLONED) {
            "NP_CLOSING_NULL"
        } else if is_on_exception_path {
            "NP_ALWAYS_NULL_EXCEPTION"
        } else if is_duplicated {
            "NP_NULL_ON_SOME_PATH"
        } else {
            "NP_ALWAYS_NULL"
        };
        let priority = if is_on_exception_path { NORMAL_PRIORITY } else { HIGH_PRIORITY };
        let mut bug = self.method.plain_bug(kind, priority + i32::from(is_caught));
        let variable = self.variable(at, value, self.numbers.start(at.block));
        bug.annotations.push(variable.unwrap_or_else(unknown_variable));
        bug.annotations.push(BugAnnotation::SourceLine(self.line(at, "SOURCE_LINE_DEREF")));
        self.add_location_properties(&mut properties, &[at], false);
        self.report(bug, properties, at);
    }
}

fn unknown_variable() -> BugAnnotation {
    BugAnnotation::LocalVariable(LocalVariableAnnotation::new(None, -1, -1))
}
