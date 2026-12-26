//! Ports of `DerefFinder` and `UsagesRequiringNonNullValues`: where a method needs that a value is
//! not null, and why.

use std::collections::HashMap;
use std::rc::Rc;

use super::null_values::{arguments, called_method, method_of};
use super::{
    Dataflow, Frame, Knowledge, MethodAnalyses, Result, TypeFrame, ValueNumber, ValueNumbering,
};
use crate::analysis::{FoundField, MemberId};
use crate::cfg::{Instruction, Location, ENTRY};
use crate::classfile::instructions::op;
use crate::nullness::{Element, NullnessAnnotation};

#[derive(Clone)]
pub enum RequiredUse {
    Dereferenced,
    NullChecked,
    /// From a method that must not return null.
    Returned,
    /// To a method, with the index of the parameter.
    Passed(Rc<MemberId>, usize),
    Stored(FoundField),
}

impl RequiredUse {
    pub fn role(&self) -> &'static str {
        match self {
            Self::Dereferenced => "SOURCE_LINE_DEREF",
            Self::NullChecked => "SOURCE_LINE_NULL_CHECKED",
            Self::Returned => "SOURCE_LINE_RETURNED",
            Self::Passed(..) => "SOURCE_LINE_INVOKED",
            Self::Stored(_) => "SOURCE_LINE_STORED",
        }
    }
}

/// By position in the bytecode.
#[derive(Default)]
pub struct RequiredUses(HashMap<i32, Vec<(ValueNumber, RequiredUse)>>);

struct Finder<'m, 'a> {
    analyses: &'m MethodAnalyses<'a>,
    knowledge: Knowledge<'a>,
    this: Option<ValueNumber>,
    uses: RequiredUses,
}

impl RequiredUses {
    /// If an analysis fails, those found until then.
    // TODO: log the error.
    pub fn find(analyses: &MethodAnalyses) -> Self {
        let knowledge = analyses.knowledge();
        let mut finder = Finder { analyses, knowledge, this: None, uses: Self::default() };
        let _ = finder.run();
        finder.uses
    }

    /// Also for a value that was merged into the one that is used.
    pub fn get(
        &self,
        position: i32,
        value: ValueNumber,
        numbers: &Dataflow<ValueNumbering>,
    ) -> Option<&RequiredUse> {
        let is_merged = |used: ValueNumber| {
            used.has_flag(ValueNumber::PHI_NODE)
                && numbers.analysis.with_numbers(|numbers| {
                    numbers.transitive_inputs(used).contains(&value.number)
                })
        };
        let mut uses = self.0.get(&position)?.iter();
        uses.find(|(used, _)| *used == value || is_merged(*used)).map(|(_, usage)| usage)
    }
}

impl Finder<'_, '_> {
    fn add(&mut self, at: Location, value: ValueNumber, usage: RequiredUse) {
        if Some(value) != self.this {
            let position = self.analyses.cfg.code.position(at.handle);
            self.uses.0.entry(position).or_default().push((value, usage));
        }
    }

    fn is_required(&self, element: Element) -> bool {
        self.knowledge.nullness().annotation(&element) == Some(NullnessAnnotation::NonNull)
    }

    fn run(&mut self) -> Result<()> {
        let cfg = self.analyses.cfg.clone();
        let numbers = self.analyses.value_numbers()?.clone();
        let types = self.analyses.types()?.clone();
        if !cfg.code.is_static {
            self.this = Some(*numbers.start(ENTRY).frame.get(0));
        }
        for block in cfg.blocks().filter(|block| cfg.is_null_check(*block)) {
            let frame = &numbers.start(block).frame;
            let Some(handle) = cfg.block(block).thrower.filter(|_| frame.is_valid()) else {
                continue;
            };
            let object = *frame.stack_value(cfg.code.instruction(handle).consumed() - 1)?;
            self.add(Location { handle, block }, object, RequiredUse::Dereferenced);
        }
        let method = method_of(&cfg.code, self.knowledge);
        let must_return = self.is_required(Element::Method((*method).clone()));
        for at in cfg.locations() {
            let frame = numbers.at(at)?.frame;
            let types_at = types.at(at)?;
            let instruction = cfg.code.instruction(at.handle);
            match instruction.opcode {
                op::IFNONNULL if cfg.code.is_explicit_null_check(at.handle) => {
                    // Even for `this`.
                    let position = cfg.code.position(at.handle);
                    let checked = (*frame.peek()?, RequiredUse::NullChecked);
                    self.uses.0.entry(position).or_default().push(checked);
                }
                op::ARETURN if must_return => {
                    self.add(at, *frame.peek()?, RequiredUse::Returned);
                }
                op::PUTFIELD | op::PUTSTATIC => {
                    if let Some(field) = self.required_field(instruction) {
                        self.add(at, *frame.peek()?, RequiredUse::Stored(field));
                    }
                }
                _ if instruction.is_call() => {
                    let Some(called) = called_method(instruction, self.knowledge) else { continue };
                    let nullness = self.knowledge.nullness();
                    let is_annotated = |index: usize| nullness.must_be_nonnull(&called, index);
                    self.add_arguments(at, &called, &frame, is_annotated)?;
                    let dereferenced = self.dereferenced_by_targets(instruction, &types_at);
                    self.add_arguments(at, &called, &frame, |index| {
                        frame.is_valid() && index < 32 && dereferenced & 1 << index != 0
                    })?;
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn add_arguments(
        &mut self,
        at: Location,
        called: &Rc<MemberId>,
        frame: &Frame<ValueNumber>,
        is_required: impl Fn(usize) -> bool,
    ) -> Result<()> {
        for (index, (_, depth)) in arguments(&called.descriptor).into_iter().enumerate() {
            if is_required(index) {
                let usage = RequiredUse::Passed(called.clone(), index);
                self.add(at, *frame.stack_value(depth)?, usage);
            }
        }
        Ok(())
    }

    /// Parameters that all methods dereference that a call may run, as bits.
    fn dereferenced_by_targets(&self, call: &Instruction, types: &TypeFrame) -> u32 {
        let Ok(analysis) = self.analyses.types().map(|types| &types.analysis) else { return 0 };
        let targets = analysis.concrete_call_targets(call, types);
        let targets = self.knowledge.classes.problems.check(targets).unwrap_or_default();
        let known = self.knowledge.nullness.dereferenced.borrow();
        let parameters = targets.iter().map(|target| known.get(&target.id).copied());
        parameters.reduce(|a, b| a.zip(b).map(|(a, b)| a & b)).flatten().unwrap_or(0)
    }

    fn required_field(&self, instruction: &Instruction) -> Option<FoundField> {
        let Knowledge { classes, members, .. } = self.knowledge;
        let member = MemberId::as_ref(instruction.member()?);
        let is_static = instruction.opcode == op::PUTSTATIC;
        let field = members.field_with_access(classes, member, is_static);
        self.is_required(Element::Field((*field.id).clone())).then_some(field)
    }
}
