//! Instructions with resolved operands, as BCEL's `generic` package has them.

use std::rc::Rc;

use super::loadable::Loadable;
use crate::analysis::MemberId;
use crate::classfile::descriptor::{arguments_size, return_type, size_of};
use crate::classfile::instructions::{op, Instruction as RawInstruction};
use crate::classfile::opcode_tables::{consumed, produced, VARIES};
use crate::classfile::{Constant, ConstantPool, MemberRef, ParseError};

/// Replaces `x == null ? 1 : 0` and the like; the opcode is one that the JVM reserves.
pub const NULL2Z: u8 = 0xFE;
pub const NONNULL2Z: u8 = 0xFF;

/// An instruction by its place in the method.
pub type Handle = usize;

#[derive(Debug, Clone, PartialEq)]
pub struct Case {
    pub key: i32,
    pub offset: i32,
    pub target: Handle,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Operand {
    None,
    Local(u16),
    Increment { local: u16, amount: i16 },
    /// `bipush` and `sipush`
    Number(i16),
    /// The element type of `newarray`.
    Primitive(u8),
    /// `ldc` and its variants
    Constant { index: u16, value: Loadable },
    /// Slashed, or an array descriptor.
    Class { index: u16, name: Rc<str> },
    MultiArray { index: u16, name: Rc<str>, dimensions: u8 },
    Member { index: u16, member: Rc<MemberId>, arguments: u8 },
    Dynamic { index: u16, name: Rc<str>, descriptor: Rc<str> },
    Jump(Handle),
    Switch { default: Handle, cases: Vec<Case> },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Instruction {
    pub opcode: u8,
    length: usize,
    pub operand: Operand,
}

/// A jump goes to somewhere that is not the start of an instruction, or the like.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidCode;

impl From<ParseError> for InvalidCode {
    fn from(_: ParseError) -> Self {
        Self
    }
}

impl Instruction {
    pub fn simple(opcode: u8) -> Self {
        Self { opcode, length: 1, operand: Operand::None }
    }

    pub fn jump(opcode: u8, target: Handle) -> Self {
        Self { opcode, length: 3, operand: Operand::Jump(target) }
    }

    pub fn on_member(opcode: u8, member: Rc<MemberId>) -> Self {
        Self { opcode, length: 3, operand: Operand::Member { index: 0, member, arguments: 0 } }
    }

    /// `handle_at` finds the instruction at an offset.
    pub fn resolve(
        raw: &RawInstruction,
        constants: &ConstantPool,
        handle_at: impl Fn(i64) -> Option<Handle>,
    ) -> Result<Self, InvalidCode> {
        let target = |pc: i64| handle_at(pc).ok_or(InvalidCode);
        let operands = raw.operands;
        let short = |at: usize| i16::from_be_bytes([operands[at], operands[at + 1]]);
        let class = |index: u16| constants.class_name(index).map(Rc::from);
        let mut length = raw.next_pc() - raw.pc;
        let operand = match raw.opcode {
            op::BIPUSH => Operand::Number((operands[0] as i8).into()),
            op::SIPUSH => Operand::Number(short(0)),
            op::NEWARRAY => Operand::Primitive(operands[0]),
            op::LDC | op::LDC_W | op::LDC2_W => {
                let index = if raw.opcode == op::LDC { operands[0].into() } else { raw.index() };
                Operand::Constant { index, value: Loadable::resolve(constants, index)? }
            }
            op::IINC if raw.is_wide => Operand::Increment { local: raw.index(), amount: short(2) },
            op::IINC => {
                Operand::Increment { local: operands[0].into(), amount: (operands[1] as i8).into() }
            }
            op::NEW | op::ANEWARRAY | op::CHECKCAST | op::INSTANCEOF => {
                Operand::Class { index: raw.index(), name: class(raw.index())? }
            }
            op::MULTIANEWARRAY => {
                let index = raw.index();
                Operand::MultiArray { index, name: class(index)?, dimensions: operands[2] }
            }
            op::GETSTATIC..=op::INVOKEINTERFACE => {
                let index = raw.index();
                let is_static =
                    matches!(raw.opcode, op::GETSTATIC | op::PUTSTATIC | op::INVOKESTATIC);
                let member = MemberId::unresolved(constants.member(index)?, is_static);
                let arguments = operands.get(2).copied().unwrap_or(0);
                Operand::Member { index, member: Rc::new(member), arguments }
            }
            op::INVOKEDYNAMIC => {
                let index = raw.index();
                let Constant::InvokeDynamic { name_and_type, .. } = constants.get(index)? else {
                    return Err(InvalidCode);
                };
                let (name, descriptor) = constants.name_and_type(*name_and_type)?;
                Operand::Dynamic { index, name: name.into(), descriptor: descriptor.into() }
            }
            op::TABLESWITCH | op::LOOKUPSWITCH => {
                let (default, cases) = raw.switch_table().ok_or(InvalidCode)?;
                let resolve = |(key, offset): (i32, i32)| {
                    let target = target(raw.pc as i64 + i64::from(offset))?;
                    Ok(Case { key, offset, target })
                };
                let cases = cases.into_iter().map(resolve).collect::<Result<_, InvalidCode>>()?;
                Operand::Switch { default: target(raw.pc as i64 + i64::from(default))?, cases }
            }
            _ => match (raw.branch_target(), raw.register()) {
                (Some(pc), _) => Operand::Jump(target(pc)?),
                (_, Some(local)) => {
                    // BCEL forgets a `wide` that is not needed, except for `ret`.
                    if raw.is_wide && local < 256 && raw.opcode != op::RET {
                        length = 2;
                    }
                    Operand::Local(local)
                }
                _ => Operand::None,
            },
        };
        Ok(Self { opcode: raw.opcode, length, operand })
    }

    pub fn length(&self) -> usize {
        self.length
    }

    /// The field or method that the instruction refers to.
    pub fn member(&self) -> Option<&Rc<MemberId>> {
        match &self.operand {
            Operand::Member { member, .. } => Some(member),
            _ => None,
        }
    }

    /// The method that is called, or the field that is accessed; the class of a dynamic call is empty.
    pub fn reference(&self) -> Option<MemberRef<'_>> {
        match &self.operand {
            Operand::Dynamic { name, descriptor, .. } => {
                Some(MemberRef { class: "", name, descriptor })
            }
            _ => self.member().map(|member| MemberId::as_ref(member)),
        }
    }

    /// The jump target, or the default target of a switch.
    pub fn target(&self) -> Option<Handle> {
        match self.operand {
            Operand::Jump(target) | Operand::Switch { default: target, .. } => Some(target),
            _ => None,
        }
    }

    pub fn local(&self) -> Option<u16> {
        match self.operand {
            Operand::Local(local) | Operand::Increment { local, .. } => Some(local),
            _ => None,
        }
    }

    /// The value of `iconst_m1` to `iconst_5`.
    pub fn int_constant(&self) -> Option<i32> {
        (op::ICONST_M1..=op::ICONST_5)
            .contains(&self.opcode)
            .then(|| i32::from(self.opcode) - i32::from(op::ICONST_0))
    }

    /// Conditional jumps.
    pub fn is_if(&self) -> bool {
        matches!(self.opcode, op::IFEQ..=op::IF_ACMPNE | op::IFNULL | op::IFNONNULL)
    }

    pub fn is_goto(&self) -> bool {
        matches!(self.opcode, op::GOTO | op::GOTO_W)
    }

    pub fn is_jsr(&self) -> bool {
        matches!(self.opcode, op::JSR | op::JSR_W)
    }

    pub fn is_switch(&self) -> bool {
        matches!(self.opcode, op::TABLESWITCH | op::LOOKUPSWITCH)
    }

    /// Jumps, `jsr` and switches.
    pub fn is_branch(&self) -> bool {
        self.target().is_some()
    }

    pub fn is_load(&self) -> bool {
        matches!(self.opcode, op::ILOAD..=op::ALOAD_3)
    }

    pub fn is_store(&self) -> bool {
        matches!(self.opcode, op::ISTORE..=op::ASTORE_3)
    }

    pub fn is_return(&self) -> bool {
        matches!(self.opcode, op::IRETURN..=op::RETURN)
    }

    pub fn is_call(&self) -> bool {
        matches!(self.opcode, op::INVOKEVIRTUAL..=op::INVOKEDYNAMIC)
    }

    /// The number of words popped.
    pub fn consumed(&self) -> usize {
        match (&self.operand, consumed(self.opcode)) {
            (Operand::MultiArray { dimensions, .. }, _) => (*dimensions).into(),
            (Operand::Member { arguments, .. }, _) if self.opcode == op::INVOKEINTERFACE => {
                (*arguments).into()
            }
            (Operand::Member { member, .. }, VARIES) if self.is_call() => {
                usize::from(self.opcode != op::INVOKESTATIC) + arguments_size(&member.descriptor)
            }
            (Operand::Member { member, .. }, VARIES) => {
                usize::from(self.opcode == op::PUTFIELD) + size_of(&member.descriptor)
            }
            (Operand::Dynamic { descriptor, .. }, _) => arguments_size(descriptor),
            _ if self.opcode >= NULL2Z => 1,
            (_, words) => words.unsigned_abs().into(),
        }
    }

    /// The number of words pushed.
    pub fn produced(&self) -> usize {
        match (&self.operand, produced(self.opcode)) {
            (Operand::Member { member, .. }, VARIES) if self.is_call() => {
                size_of(return_type(&member.descriptor))
            }
            (Operand::Member { member, .. }, VARIES) => size_of(&member.descriptor),
            (Operand::Dynamic { descriptor, .. }, _) => size_of(return_type(descriptor)),
            _ if self.opcode >= NULL2Z => 1,
            (_, words) => words.unsigned_abs().into(),
        }
    }
}
