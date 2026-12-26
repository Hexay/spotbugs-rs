//! What `InstructionHandle.toString` of BCEL makes of the instructions of a method.

use std::fmt::{self, Display, Formatter};

use super::instruction::{Handle, Instruction, Operand, NONNULL2Z, NULL2Z};
use super::method_code::MethodCode;
use crate::classfile::instructions::op;
use crate::classfile::opcode_tables::NAMES;
use crate::classfile::ConstantPool;

const ITSELF: &str = "<points to itself>";

struct Description<'a> {
    code: &'a MethodCode,
    handle: Handle,
    is_verbose: bool,
}

impl MethodCode {
    /// `InstructionHandle.toString()`
    pub fn describe(&self, handle: Handle) -> impl Display + '_ {
        Description { code: self, handle, is_verbose: true }
    }

    /// `InstructionHandle.toString(false)`
    pub fn describe_briefly(&self, handle: Handle) -> impl Display + '_ {
        Description { code: self, handle, is_verbose: false }
    }

    /// The same code with constants for the members that `simplify` refers to. The original adds
    /// them to the constants of the class, which the methods of the class share.
    pub fn with_added_constants(&self, constants: &mut ConstantPool) -> Self {
        let mut code = self.clone();
        for handle in self.handles() {
            let mut instruction = self.instruction(handle).clone();
            let is_field = !instruction.is_call();
            let Operand::Member { index: index @ 0, member, .. } = &mut instruction.operand else {
                continue;
            };
            *index = constants.add_member((**member).as_ref(), is_field);
            code.replace(handle, instruction);
        }
        code
    }
}

impl Display for Description<'_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write!(f, "{:4}: ", self.code.position(self.handle))?;
        self.write_instruction(self.handle, f)
    }
}

impl Description<'_> {
    fn write_instruction(&self, handle: Handle, f: &mut Formatter<'_>) -> fmt::Result {
        let instruction = self.code.instruction(handle);
        self.write_without_targets(instruction, f)?;
        if let Some(target) = instruction.target() {
            match target == handle && self.is_verbose {
                true => write!(f, " -> {ITSELF}")?,
                false => write!(f, " -> {}", self.code.position(target))?,
            }
        }
        let Operand::Switch { cases, .. } = &instruction.operand else { return Ok(()) };
        if !self.is_verbose {
            return f.write_str(" ...");
        }
        for case in cases {
            write!(f, "({}, ", case.key)?;
            match case.target == handle {
                true => f.write_str(ITSELF)?,
                false => self.write_instruction(case.target, f)?,
            }
            write!(f, " = {{{}}})", case.offset)?;
        }
        Ok(())
    }

    fn write_without_targets(&self, instruction: &Instruction, f: &mut Formatter<'_>) -> fmt::Result {
        let opcode = instruction.opcode;
        f.write_str(match opcode {
            NULL2Z => "impdep1",
            NONNULL2Z => "impdep2",
            opcode => NAMES.get(usize::from(opcode)).copied().unwrap_or("<illegal opcode>"),
        })?;
        if self.is_verbose {
            write!(f, "[{opcode}]({})", instruction.length())?;
        }
        match &instruction.operand {
            // Short forms name the variable already.
            Operand::Local(_)
                if matches!(opcode, op::ILOAD_0..=op::ALOAD_3 | op::ISTORE_0..=op::ASTORE_3) =>
            {
                Ok(())
            }
            Operand::Local(local) => write!(f, " {local}"),
            Operand::Increment { local, amount } => write!(f, " {local} {amount}"),
            Operand::Number(number) => write!(f, " {number}"),
            Operand::Primitive(kind) => write!(f, " {}", primitive_name(*kind)),
            Operand::MultiArray { index, dimensions, .. } => {
                write!(f, " {index} {index} {dimensions}")
            }
            Operand::Constant { index, .. }
            | Operand::Class { index, .. }
            | Operand::Member { index, .. }
            | Operand::Dynamic { index, .. } => write!(f, " {index}"),
            Operand::None | Operand::Jump(_) | Operand::Switch { .. } => Ok(()),
        }
    }
}

fn primitive_name(kind: u8) -> &'static str {
    const NAMES: [&str; 8] = ["boolean", "char", "float", "double", "byte", "short", "int", "long"];
    kind.checked_sub(4).and_then(|i| NAMES.get(usize::from(i))).copied().unwrap_or("<illegal type>")
}
