//! Port of `FindUselessObjects`: objects that are created and changed, but never used.

mod transfer;
mod values;

use super::context::ClassContext;
use super::method_context::MethodContext;
use crate::analysis::{methods_in_call_order, MemberId, MethodEffect};
use crate::bugs::{BugAnnotation, BugReporter, TypeAnnotation, NORMAL_PRIORITY};
use crate::cfg::{BlockId, EdgeKind, Location};
use crate::classfile::instructions::op;
use crate::classfile::reader;
use crate::dataflow::{MethodAnalyses, Result, TypeFrame, ValueFrame};
use crate::java::JavaHashMap;
use values::{ValueInfo, Values};

const MAX_ITERATIONS: usize = 50;

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> reader::Result<()> {
    for method in methods_in_call_order(class.class)? {
        if let Some(code) = method.code() {
            // TODO: log errors other than skipped methods.
            let _ = analyze(&MethodContext { class, method, code }, bugs);
        }
    }
    Ok(())
}

/// Where values are looked at.
#[derive(Clone, Copy)]
enum Place {
    At(Location),
    /// A block for the exceptions of an instruction that has no other way out.
    Thrower(BlockId),
}

struct Subject<'a> {
    method: &'a MethodContext<'a>,
    analyses: &'a MethodAnalyses<'a>,
}

fn analyze(method: &MethodContext, bugs: &mut BugReporter) -> Result<()> {
    let analyses = method.analyses()?;
    analyses.types()?;
    let subject = Subject { method, analyses: &analyses };
    let observed = subject.new_objects()?;
    if observed.is_empty() {
        return Ok(());
    }
    let mut values = Values::new(observed, analyses.value_numbers()?);
    let places = subject.places();
    for _ in 0..MAX_ITERATIONS {
        let mut has_changed = false;
        for place in &places {
            if values.is_done() {
                break;
            }
            has_changed |= subject.transfer(*place, &mut values)?;
        }
        if !has_changed {
            values.useless().for_each(|value| subject.report(value, bugs));
            return Ok(());
        }
    }
    // TODO: log that the method cannot be analyzed.
    Ok(())
}

impl Subject<'_> {
    /// The arrays and objects that are created without side effects, by their value numbers.
    fn new_objects(&self) -> Result<JavaHashMap<i32, ValueInfo>> {
        let (numbers, types) = (self.analyses.value_numbers()?, self.analyses.types()?);
        let effects = &self.method.class.shared.effects;
        let mut found = JavaHashMap::new();
        for at in self.analyses.cfg.locations() {
            let instruction = self.analyses.cfg.code.instruction(at.handle);
            let (number, kind) = match instruction.opcode {
                op::ANEWARRAY | op::NEWARRAY | op::MULTIANEWARRAY => {
                    let number = numbers.after(at)?.frame.peek()?.number;
                    let frame = types.after(at)?;
                    if !frame.is_valid() {
                        continue;
                    }
                    (number, frame.peek()?.kind.clone())
                }
                op::INVOKESPECIAL => {
                    let is_pure = |called: &MemberId| {
                        called.name == "<init>" && effects.of(called) == MethodEffect::None
                    };
                    if !instruction.member().is_some_and(|called| is_pure(called)) {
                        continue;
                    }
                    let depth = instruction.consumed() - 1;
                    let number = numbers.at(at)?.frame.stack_value(depth)?.number;
                    let frame = types.at(at)?;
                    if !frame.is_valid() {
                        continue;
                    }
                    (number, frame.stack_value(depth)?.kind.clone())
                }
                _ => continue,
            };
            found.insert(number, ValueInfo::new(number, at, kind));
        }
        if !self.analyses.cfg.is_static() {
            found.remove(&numbers.analysis.entry_value(0).number);
        }
        Ok(found)
    }

    fn places(&self) -> Vec<Place> {
        let cfg = &self.analyses.cfg;
        let throwers = cfg.blocks().filter(|block| {
            cfg.block(*block).thrower.is_some()
                && cfg.outgoing_of_kind(*block, EdgeKind::FallThrough).is_none()
        });
        cfg.locations().map(Place::At).chain(throwers.map(Place::Thrower)).collect()
    }

    fn values_before(&self, place: Place) -> Result<ValueFrame> {
        let numbers = self.analyses.value_numbers()?;
        match place {
            Place::At(at) => numbers.at(at),
            Place::Thrower(block) => Ok(numbers.start(block).clone()),
        }
    }

    fn values_after(&self, place: Place) -> Result<ValueFrame> {
        let numbers = self.analyses.value_numbers()?;
        match place {
            Place::At(at) => numbers.after(at),
            Place::Thrower(block) => Ok(numbers.result(block).clone()),
        }
    }

    fn types_before(&self, place: Place) -> Result<TypeFrame> {
        let types = self.analyses.types()?;
        match place {
            Place::At(at) => types.at(at),
            Place::Thrower(block) => Ok(types.start(block).clone()),
        }
    }

    fn report(&self, value: &ValueInfo, bugs: &mut BugReporter) {
        let Self { method, analyses } = self;
        let kind = match value.variable {
            Some(_) => "UC_USELESS_OBJECT",
            None => "UC_USELESS_OBJECT_STACK",
        };
        let mut bug = method.plain_bug(kind, NORMAL_PRIORITY);
        bug.annotations.extend(value.variable.as_deref().map(BugAnnotation::string));
        let role = TypeAnnotation::DEFAULT_ROLE;
        bug.annotations.push(method.class.described_type(&value.kind, role));
        let line = method.source_line_of(&analyses.cfg, value.created);
        bug.annotations.push(BugAnnotation::SourceLine(line));
        bugs.report(bug);
    }
}
