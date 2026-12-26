//! `registerSourceSinkLocations`: where values with a type qualifier come from and go to.

use std::rc::Rc;

use super::validation::validate;
use super::{FlowEnd, FlowEndKind, QualifiedMethod, QualifierFacts};
use crate::analysis::MemberId;
use crate::cfg::{Instruction, Loadable, Location, Operand, ENTRY};
use crate::classfile::descriptor::{argument_types, size_of};
use crate::classfile::instructions::op;
use crate::dataflow::{arguments, called_method, Result, ValueNumber};
use crate::fast_hash::FastMap;
use crate::nullness::{Element, QualifierId, TypeQualifier, When};

pub(super) type Ends = FastMap<Location, Vec<Rc<FlowEnd>>>;

pub struct Builder<'m, 'a> {
    method: &'m QualifiedMethod<'a>,
    id: QualifierId,
    qualifier: TypeQualifier,
    facts: &'m QualifierFacts,
    ends: Ends,
}

impl<'m, 'a> Builder<'m, 'a> {
    pub fn new(
        method: &'m QualifiedMethod<'a>,
        id: QualifierId,
        facts: &'m QualifierFacts,
    ) -> Self {
        let qualifier = method.knowledge.nullness.qualifiers.get(id).clone();
        Self { method, id, qualifier, facts, ends: Ends::default() }
    }

    pub fn sources(mut self) -> Result<Ends> {
        self.add_parameters();
        for at in self.method.cfg.locations() {
            let instruction = self.method.cfg.code.instruction(at.handle);
            if instruction.is_call() {
                self.add_returned(at, instruction)?;
            } else if matches!(instruction.opcode, op::GETFIELD | op::GETSTATIC) {
                let when = self.field(instruction).filter(|(field, _)| field.is_resolved);
                if let Some((_, when)) = when {
                    self.add_top_value(FlowEndKind::FieldLoad, at, when)?;
                }
            } else if let Some(constant) = pushed_constant(instruction) {
                let knowledge = self.method.knowledge;
                let opcode = instruction.opcode;
                let when = match validate(knowledge, &self.qualifier, constant.as_ref(), opcode) {
                    Some(when) => when,
                    None if self.qualifier.is_strict => continue,
                    None => When::Unknown,
                };
                self.add_top_value(FlowEndKind::Constant(constant), at, when)?;
            } else if matches!(instruction.produced(), 1 | 2)
                && instruction.local().is_none()
                && instruction.opcode != op::CHECKCAST
            {
                self.add_top_value(FlowEndKind::Other, at, When::Unknown)?;
            }
        }
        Ok(self.ends)
    }

    pub fn sinks(mut self) -> Result<Ends> {
        let own = Element::Method((*self.method.id).clone());
        let returns = !self.method.id.descriptor.ends_with(")V");
        let returned = returns.then(|| self.effective(&own)).flatten();
        for at in self.method.cfg.locations() {
            let instruction = self.method.cfg.code.instruction(at.handle);
            let (kind, when) = match instruction.opcode {
                op::IRETURN..=op::ARETURN => (FlowEndKind::Return, returned),
                op::PUTFIELD | op::PUTSTATIC => {
                    (FlowEndKind::FieldStore, self.field(instruction).and_then(|(_, when)| when))
                }
                _ => {
                    self.add_arguments(at, instruction)?;
                    continue;
                }
            };
            let frame = self.method.numbers.at(at)?.frame;
            if frame.is_valid() {
                self.add(kind, at, *frame.peek()?, when);
            }
        }
        Ok(self.ends)
    }

    fn effective(&self, element: &Element) -> Option<When> {
        self.method.knowledge.nullness().effective_for(self.id, element)
    }

    fn field(&self, instruction: &Instruction) -> Option<(Rc<MemberId>, Option<When>)> {
        let knowledge = self.method.knowledge;
        let field = MemberId::as_ref(instruction.member()?);
        let is_static = matches!(instruction.opcode, op::GETSTATIC | op::PUTSTATIC);
        let field = knowledge.members.field(knowledge.classes, field, is_static);
        let when = self.effective(&Element::Field((*field).clone()));
        Some((field, when))
    }

    fn add(&mut self, kind: FlowEndKind, at: Location, value: ValueNumber, when: Option<When>) {
        let when = when.unwrap_or(When::Unknown);
        self.ends.entry(at).or_default().push(Rc::new(FlowEnd { kind, at, value, when }));
    }

    /// `registerTopOfStackSource`
    fn add_top_value(
        &mut self,
        kind: FlowEndKind,
        at: Location,
        when: impl Into<Option<When>>,
    ) -> Result<()> {
        let when = when.into();
        if !self.qualifier.is_strict && matches!(when, None | Some(When::Unknown)) {
            return Ok(());
        }
        let frame = self.method.numbers.after(at)?.frame;
        if frame.is_valid() {
            self.add(kind, at, *frame.peek()?, when);
        }
        Ok(())
    }

    fn add_parameters(&mut self) {
        let method = self.method;
        let handle = method.cfg.block(ENTRY).first();
        let Some(at) = handle.map(|handle| Location { handle, block: ENTRY }) else { return };
        let mut local = usize::from(!method.id.is_static);
        for (index, kind) in argument_types(&method.id.descriptor).enumerate() {
            let when = self.effective(&Element::Parameter((*method.id).clone(), index));
            let value = method.numbers.analysis.entry_value(local);
            self.add(FlowEndKind::Parameter { index, local }, at, value, when);
            local += size_of(kind);
        }
    }

    fn add_returned(&mut self, at: Location, call: &Instruction) -> Result<()> {
        let Some(called) = called_method(call, self.method.knowledge) else { return Ok(()) };
        if called.descriptor.ends_with(")V")
            || self.method.conversions.contains(&at.handle)
            || !called.is_resolved
        {
            return Ok(());
        }
        let when = self.effective(&Element::Method((*called).clone()));
        let when = when.or_else(|| self.facts.returned(&called, self.id));
        self.add_top_value(FlowEndKind::Returned, at, when)
    }

    fn add_arguments(&mut self, at: Location, instruction: &Instruction) -> Result<()> {
        let called = called_method(instruction, self.method.knowledge);
        let Some(called) = called.filter(|called| !called.descriptor.starts_with("()")) else {
            return Ok(());
        };
        let frame = self.method.numbers.at(at)?.frame;
        if !frame.is_valid() || self.method.conversions.contains(&at.handle) {
            return Ok(());
        }
        for (index, (_, depth)) in arguments(&called.descriptor).into_iter().enumerate() {
            let when = self.effective(&Element::Parameter((*called).clone(), index));
            let when = when.or_else(|| self.facts.parameter(&called, index, self.id));
            self.add(FlowEndKind::Argument, at, *frame.stack_value(depth)?, when);
        }
        Ok(())
    }
}

/// The value of an instruction that only pushes a constant; nothing in it stands for null.
fn pushed_constant(instruction: &Instruction) -> Option<Option<Loadable>> {
    let opcode = instruction.opcode;
    let above = |first: u8| i32::from(opcode - first);
    Some(Some(match (&instruction.operand, opcode) {
        (_, op::ACONST_NULL) => return Some(None),
        (Operand::Constant { value, .. }, _) => value.clone(),
        (Operand::Number(value), _) => Loadable::Int(i32::from(*value)),
        (_, op::LCONST_0..=op::LCONST_1) => Loadable::Long(above(op::LCONST_0).into()),
        (_, op::FCONST_0..=op::FCONST_2) => {
            Loadable::Float((above(op::FCONST_0) as f32).to_bits())
        }
        (_, op::DCONST_0..=op::DCONST_1) => {
            Loadable::Double(f64::from(above(op::DCONST_0)).to_bits())
        }
        _ => Loadable::Int(instruction.int_constant()?),
    }))
}
