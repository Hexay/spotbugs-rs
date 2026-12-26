//! Port of `ConstantAnalysis`: which words hold a known constant.

use std::rc::Rc;

use super::stack_moves::{model_move, model_plainly};
use super::{Analysis, AnalysisError, Frame, Result};
use crate::cfg::{Cfg, Direction, EdgeId, Loadable, Location, Operand};
use crate::classfile::instructions::op;
use crate::java::{double_to_string, float_to_string};
use crate::types::Type;

/// `None` stands for `NOT_CONSTANT`.
pub type ConstantFrame = Frame<Option<Loadable>>;

pub struct Constants {
    cfg: Rc<Cfg>,
}

impl Constants {
    pub fn new(cfg: Rc<Cfg>) -> Self {
        Self { cfg }
    }
}

impl Analysis for Constants {
    type Fact = ConstantFrame;

    fn cfg(&self) -> &Rc<Cfg> {
        &self.cfg
    }

    fn direction(&self) -> Direction {
        Direction::Forward
    }

    fn top(&self) -> ConstantFrame {
        Frame::top(self.cfg.code.max_locals)
    }

    fn entry_fact(&self) -> Result<ConstantFrame> {
        Ok(Frame::with_locals(vec![None; self.cfg.code.max_locals]))
    }

    fn is_top(&self, fact: &ConstantFrame) -> bool {
        fact.is_top()
    }

    fn is_valid(&self, fact: &ConstantFrame) -> bool {
        fact.is_valid()
    }

    fn is_same(&self, a: &ConstantFrame, b: &ConstantFrame) -> bool {
        a.is_same(b, |a, b| a == b)
    }

    fn transfer_instruction(&self, at: Location, frame: &mut ConstantFrame) -> Result<()> {
        let instruction = self.cfg.code.instruction(at.handle);
        let pushed = match &instruction.operand {
            Operand::Increment { local, amount } => {
                let slot = usize::from(*local);
                let value = match frame.get(slot) {
                    Some(Loadable::Int(value)) => {
                        Some(Loadable::Int(value.wrapping_add(i32::from(*amount))))
                    }
                    _ => None,
                };
                frame.set(slot, value);
                return Ok(());
            }
            Operand::Number(value) => Loadable::Int(i32::from(*value)),
            Operand::Constant { value: Loadable::Unsupported, .. } => {
                return Err(AnalysisError::Failed("Unknown or invalid constant type".to_owned()));
            }
            Operand::Constant { value, .. } => value.clone(),
            _ => match instruction.opcode {
                opcode @ op::ICONST_M1..=op::ICONST_5 => {
                    Loadable::Int(i32::from(opcode) - i32::from(op::ICONST_0))
                }
                _ if model_move(frame, instruction)? => return Ok(()),
                _ => return model_plainly(frame, instruction, &None),
            },
        };
        for _ in 0..instruction.produced() {
            frame.push(Some(pushed.clone()));
        }
        Ok(())
    }

    fn meet(
        &self,
        mut fact: ConstantFrame,
        edge: EdgeId,
        result: &mut ConstantFrame,
        _: bool,
    ) -> Result<()> {
        if fact.is_valid() && self.cfg.edge(edge).kind.is_exception() {
            fact.clear_stack();
            fact.push(None);
        }
        if result.starts_merge(&fact) {
            for (known, other) in result.slots_mut().iter_mut().zip(fact.slots()) {
                if known != other {
                    *known = None;
                }
            }
        }
        Ok(())
    }

    fn describe(&self, fact: &ConstantFrame) -> String {
        fact.describe("|", |_, value| match value {
            Some(value) => format!("<{}>", describe_constant(value)),
            None => "-".to_owned(),
        })
    }
}

fn describe_constant(value: &Loadable) -> String {
    match value {
        Loadable::Int(value) => value.to_string(),
        Loadable::Long(value) => value.to_string(),
        Loadable::Float(bits) => float_to_string(f32::from_bits(*bits)),
        Loadable::Double(bits) => double_to_string(f64::from_bits(*bits)),
        Loadable::String(text) => text.to_string(),
        Loadable::Class(name) => Type::of_constant(name).to_java_string(),
        // TODO: the original prints an object of BCEL.
        Loadable::Dynamic { .. } | Loadable::Unsupported => "?".to_owned(),
    }
}
