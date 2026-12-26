use std::collections::BTreeMap;

use super::absolute_values::is_math;
use super::{Found, Spot};
use crate::bugs::{BugInstance, HIGH_PRIORITY, NORMAL_PRIORITY};
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::java::table_order;
use crate::stack::{Constant, SpecialKind};

const RANDOM: &str = "java/util/Random";

/// `RandomOnceSubDetector`: generators that are thrown away after one use.
#[derive(Default)]
pub struct FreshGenerator {
    is_fresh: bool,
    created_at: usize,
    /// By program counter.
    uses: BTreeMap<usize, BugInstance>,
    most_uses: usize,
}

impl FreshGenerator {
    pub fn visit(&mut self, spot: &Spot) -> Result<()> {
        let called = spot.called.filter(|c| matches!(c.class, RANDOM | "java/security/SecureRandom"));
        match spot.at.opcode() {
            op::INVOKEVIRTUAL if self.is_fresh => {
                if called.is_some_and(|c| !matches!(c.name, "doubles" | "ints" | "longs")) {
                    let mut bug = spot.bug("DMI_RANDOM_USED_ONLY_ONCE", HIGH_PRIORITY);
                    bug.annotations.extend([spot.called_method()?, spot.line()]);
                    self.uses.insert(spot.pc(), bug);
                    self.most_uses = self.most_uses.max(self.uses.len());
                }
            }
            op::INVOKESPECIAL => {
                self.is_fresh = called.is_some_and(|c| c.name == "<init>");
                if self.is_fresh {
                    self.created_at = spot.pc();
                }
            }
            _ => {}
        }
        if let Some(target) = spot.at.instruction.branch_target() {
            let (start, end) = (usize::try_from(target).unwrap_or(0), spot.pc());
            if start < end && (1..start).contains(&self.created_at) {
                self.uses.retain(|pc, _| !(start..=end).contains(pc));
            }
        }
        Ok(())
    }

    pub fn finish(self, found: &mut Found) {
        let (offsets, bugs): (Vec<i32>, Vec<_>) =
            self.uses.into_iter().map(|(pc, bug)| (pc as i32, bug)).unzip();
        let peak = found.bugs.table_peak("fresh generators", self.most_uses);
        let mut bugs: Vec<_> = bugs.into_iter().map(Some).collect();
        for index in table_order(&offsets, peak) {
            bugs[index].take().into_iter().for_each(|bug| found.report(bug));
        }
    }
}

/// `RandomNextIntState`: what became of a random fraction so far.
#[derive(Default, Clone, Copy)]
pub enum RandomFraction {
    #[default]
    Start,
    Invoked,
    Stored(u16),
    Other,
    CastToDouble,
    Multiplied,
}

impl RandomFraction {
    pub fn visit(&mut self, spot: &Spot, found: &mut Found) {
        let opcode = spot.at.opcode();
        *self = match *self {
            Self::Start if creates_fraction(spot) => Self::Invoked,
            Self::Start => Self::Start,
            Self::Invoked => match opcode {
                op::D2I | op::F2I | op::L2I => {
                    found.accumulate(spot, spot.bug("RV_01_TO_INT", HIGH_PRIORITY));
                    Self::Start
                }
                op::DMUL => Self::Multiplied,
                op::LDC2_W if loads_min_value(spot) => Self::Start,
                op::DSTORE | op::DSTORE_0..=op::DSTORE_3 => {
                    spot.at.instruction.register().map_or(Self::Other, Self::Stored)
                }
                _ => Self::Other,
            },
            Self::Stored(register) => {
                let is_load = matches!(opcode, op::DLOAD | op::DLOAD_0..=op::DLOAD_3);
                if is_load && spot.at.instruction.register() == Some(register) {
                    Self::Invoked
                } else {
                    Self::Start
                }
            }
            Self::Other if opcode == op::I2D => Self::CastToDouble,
            Self::Other | Self::CastToDouble if opcode == op::DMUL => Self::Multiplied,
            Self::Other | Self::CastToDouble => Self::Start,
            Self::Multiplied => {
                if opcode == op::D2I {
                    let bug = spot.bug("DM_NEXTINT_VIA_NEXTDOUBLE", NORMAL_PRIORITY);
                    found.accumulate(spot, bug);
                }
                Self::Start
            }
        };
    }
}

fn creates_fraction(spot: &Spot) -> bool {
    let Some(called) = spot.called else { return false };
    match spot.at.opcode() {
        op::INVOKEVIRTUAL => {
            called.class == RANDOM && matches!(called.name, "nextDouble" | "nextFloat" | "nextLong")
        }
        op::INVOKESTATIC => is_math(called.class) && called.name == "random",
        _ => false,
    }
}

fn loads_min_value(spot: &Spot) -> bool {
    let min = f64::from(i32::MIN);
    matches!(spot.at.loaded_constant(), Ok((_, Constant::Double(value))) if value == min)
}

/// Random and hash values as indexes, although they may be negative.
pub fn find_negative_index(spot: &Spot, found: &mut Found) {
    let Some(offset) = index_offset(spot) else { return };
    let kind = match spot.stack.item(offset).borrow().special_kind {
        SpecialKind::HashcodeIntRemainder => "RV_REM_OF_HASHCODE",
        SpecialKind::RandomInt | SpecialKind::RandomIntRemainder => "RV_REM_OF_RANDOM_INT",
        _ => return,
    };
    found.accumulate(spot, spot.bug(kind, HIGH_PRIORITY));
}

/// `stackEntryThatMustBeNonnegative`
fn index_offset(spot: &Spot) -> Option<usize> {
    let is_list = match spot.at.opcode() {
        op::IALOAD..=op::SALOAD => return Some(0),
        op::IASTORE..=op::SASTORE => return Some(1),
        op::INVOKEINTERFACE => spot.called?.class == "java/util/List",
        op::INVOKEVIRTUAL => {
            matches!(spot.called?.class, "java/util/LinkedList" | "java/util/ArrayList")
        }
        _ => false,
    };
    let called = spot.called.filter(|_| is_list)?;
    match called.name {
        "add" | "set" if called.descriptor.starts_with("(I") => Some(1),
        "get" | "remove" if called.descriptor.starts_with("(I)") => Some(0),
        _ => None,
    }
}
