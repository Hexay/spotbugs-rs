//! The instruction being simulated and what it refers to, as in `DismantleBytecode`.

use std::rc::Rc;

use super::constant::Constant;
use super::StackKnowledge;
use crate::analysis::{Classes, FoundField, FoundMethod, MemberId};
pub use crate::classfile::descriptor::{argument_count, argument_types, return_type};
use crate::classfile::instructions::{op, Instruction};
use crate::classfile::opcode_tables::NAMES;
use crate::classfile::{self, ClassFile, Code,Member, MemberRef, ParseError};

/// The original throws some `RuntimeException`, logs it and forgets the whole stack.
// TODO: log it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StackError;

pub type Result<T> = std::result::Result<T, StackError>;

/// The method whose stack is simulated.
#[derive(Clone, Copy)]
pub struct Subject<'a> {
    pub class: &'a ClassFile,
    pub method: &'a Member,
    pub code: &'a Code,
    pub classes: &'a Classes<'a>,
    pub known: &'a StackKnowledge,
}

/// One instruction of the method.
#[derive(Clone, Copy)]
pub struct At<'a> {
    pub subject: Subject<'a>,
    pub instruction: Instruction<'a>,
    /// The opcodes of the last instructions, latest first, not looking through `wide`.
    // TODO: at the start of a method the original sees those of the previously visited method.
    pub previous: [u8; 4],
}

impl From<ParseError> for StackError {
    fn from(_: ParseError) -> Self {
        Self
    }
}

impl<'a> At<'a> {
    pub fn pc(&self) -> i32 {
        self.instruction.pc as i32
    }

    pub fn opcode(&self) -> u8 {
        self.instruction.opcode
    }

    /// The instruction and where it is, with `getFullyQualifiedMethodName`.
    pub fn describe(&self) -> String {
        let Subject { class, method, .. } = self.subject;
        let opcode = NAMES[usize::from(self.opcode())];
        let class = class.name.replace('/', ".");
        let signature = method.descriptor.replace('/', ".");
        format!("{opcode} @ {} in {class}.{} : {signature}", self.pc(), method.name)
    }

    pub fn register(&self) -> Result<i32> {
        self.instruction.register().map(i32::from).ok_or(StackError)
    }

    pub fn branch_target(&self) -> Result<i32> {
        self.instruction.branch_target().map(|target| target as i32).ok_or(StackError)
    }

    /// The constant of `bipush`, `sipush` and `iinc`, the element type of `newarray` or the
    /// dimensions of `multianewarray`.
    pub fn int_constant(&self) -> i32 {
        let operands = self.instruction.operands;
        let short = |at: usize| i32::from(i16::from_be_bytes([operands[at], operands[at + 1]]));
        match self.opcode() {
            op::SIPUSH => short(0),
            op::IINC if self.instruction.is_wide => short(2),
            op::IINC => (operands[1] as i8).into(),
            op::MULTIANEWARRAY => operands[2].into(),
            _ => (operands[0] as i8).into(),
        }
    }

    pub fn class_operand(&self) -> Result<&'a str> {
        Ok(self.subject.class.constants.class_name(self.instruction.index())?)
    }

    pub fn member(&self) -> Result<MemberRef<'a>> {
        Ok(self.subject.class.constants.member(self.instruction.index())?)
    }

    fn is_static(&self) -> bool {
        matches!(self.opcode(), op::GETSTATIC | op::PUTSTATIC | op::INVOKESTATIC)
    }

    /// `getXFieldOperand`
    pub fn found_field(&self) -> Result<Option<FoundField>> {
        Ok(self.subject.classes.find_field(self.member()?, self.is_static()))
    }

    /// `getXMethodOperand`
    pub fn found_method(&self) -> Result<Option<FoundMethod>> {
        Ok(self.subject.classes.find_invoked_method(self.member()?, self.is_static()))
    }

    /// `XFactory.createReferencedXField`
    pub fn field(&self) -> Result<Rc<MemberId>> {
        let Subject { classes, known, .. } = self.subject;
        Ok(known.members.field(classes, self.member()?, self.is_static()))
    }

    /// `XFactory.createReferencedXMethod`
    pub fn called_method(&self) -> Result<Rc<MemberId>> {
        let Subject { classes, known, .. } = self.subject;
        Ok(known.members.called_method(classes, self.member()?, self.is_static()))
    }

    /// The type and value that `ldc` loads.
    pub fn loaded_constant(&self) -> Result<(&'a str, Constant)> {
        use classfile::Constant as Pooled;
        let index = match self.opcode() {
            op::LDC => self.instruction.operands[0].into(),
            _ => self.instruction.index(),
        };
        let constants = &self.subject.class.constants;
        Ok(match constants.get(index)? {
            Pooled::Class(name) => {
                ("Ljava/lang/Class;", Constant::string(constants.utf8(*name)?))
            }
            Pooled::String(text) => {
                ("Ljava/lang/String;", Constant::string(constants.utf8(*text)?))
            }
            Pooled::Integer(v) => ("I", Constant::Int(*v)),
            Pooled::Float(v) => ("F", Constant::Float(*v)),
            Pooled::Double(v) => ("D", Constant::Double(*v)),
            Pooled::Long(v) => ("J", Constant::Long(*v)),
            Pooled::Dynamic { name_and_type, .. } => {
                let (name, descriptor) = constants.name_and_type(*name_and_type)?;
                (descriptor, Constant::string(name))
            }
            _ => return Err(StackError),
        })
    }
}

