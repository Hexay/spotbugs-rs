//! Port of the parts of `SwitchHandler` that recognize a `switch` over types.

use std::collections::HashSet;

use crate::cfg::{Cfg, Instruction, Location, Operand};
use crate::classfile::instructions::op;

#[derive(Default)]
pub struct TypeSwitches {
    /// Position and case offsets of the switches that may still have cases.
    open: Vec<(i32, Vec<i32>)>,
    /// Where the switches are that follow a call to `typeSwitch`.
    over_types: HashSet<i32>,
}

impl TypeSwitches {
    pub fn see(&mut self, instruction: &Instruction, pc: i32) {
        match &instruction.operand {
            Operand::Dynamic { name, .. } if &**name == "typeSwitch" => {
                self.over_types.insert(pc + 5);
            }
            Operand::Switch { cases, .. } => {
                let last_case =
                    |(start, offsets): &(i32, Vec<i32>)| start + offsets.last().unwrap_or(&0);
                self.open.retain(|switch| pc <= last_case(switch));
                self.open.push((pc, cases.iter().map(|case| case.offset).collect()));
            }
            _ => {}
        }
    }

    /// `isTypeSwitchCaseLoad`: whether the compiler added a store for the object after its cast.
    pub fn is_case_store(&self, cfg: &Cfg, at: Location) -> bool {
        let is_store =
            matches!(cfg.code.instruction(at.handle).opcode, op::ASTORE | op::ASTORE_0..=op::ASTORE_3);
        if !is_store || cfg.block(at.block).first() == Some(at.handle) {
            return false;
        }
        let cast = cfg.code.previous(at.handle);
        let cast = cast.filter(|cast| cfg.code.instruction(*cast).opcode == op::CHECKCAST);
        cast.is_some_and(|cast| self.is_case_cast(cfg.code.position(cast)))
    }

    /// `isTypeSwitchCaseCheckCast`, for the position of a cast.
    pub fn is_case_cast(&self, cast: i32) -> bool {
        let is_case = |start: i32, offset: &i32| [cast - 1, cast - 2].contains(&(start + offset));
        let mut switches = self.open.iter();
        let switch =
            switches.find(|(start, offsets)| offsets.iter().any(|offset| is_case(*start, offset)));
        switch.is_some_and(|(start, _)| self.over_types.contains(start))
    }
}
