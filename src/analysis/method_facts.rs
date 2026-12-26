//! What `ClassParserUsingASM` finds out about the code of a class.

use crate::classfile::instructions::{op, Instruction, Instructions};
use crate::classfile::reader::Result;
use crate::classfile::{ClassFile, Constant, Member};

const ACC_STATIC: u16 = 0x0008;
/// On methods.
const ACC_SYNCHRONIZED: u16 = 0x0020;
/// On fields.
const ACC_VOLATILE: u16 = 0x0040;
const ACC_NATIVE: u16 = 0x0100;

#[derive(Debug, Clone, Copy, Default)]
pub struct MethodFacts {
    /// Never returns, as far as a look at its opcodes can tell.
    pub is_unconditional_thrower: bool,
    /// Only throws `new RuntimeException("Stub!")`.
    pub is_stub: bool,
    /// Returns its parameter, or something calculated only from that. The original leaves out those
    /// whose first parameter has an annotation.
    pub is_identity: bool,
}

#[derive(PartialEq, Eq)]
enum Stub {
    None,
    TextLoaded,
    ExceptionCreated,
}

/// `IdentityMethodState`, together with the part of `ParameterLoadState` that affects it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Identity {
    Initial,
    ParameterLoaded,
    ThisLoaded,
    SecondLoaded,
    No,
}

impl MethodFacts {
    pub fn of(class: &ClassFile, method: &Member) -> Self {
        Self::read(class, method).unwrap_or_default()
    }

    fn read(class: &ClassFile, method: &Member) -> Result<Self> {
        let mut returns = method.access & ACC_NATIVE != 0;
        let [mut has_throw, mut has_unsupported, mut has_stub] = [false; 3];
        let [mut exits, mut branches, mut is_unsupported] = [false; 3];
        let mut stub = Stub::None;
        let mut identity = Identity::Initial;
        let mut is_identity = false;
        let bytecode = method.code().map_or(&[][..], |code| &code.bytecode);
        for instruction in Instructions::new(bytecode) {
            let instruction = instruction?;
            branches |= instruction.is_branch();
            match instruction.opcode {
                op::IRETURN..=op::RETURN => returns = true,
                op::ATHROW if stub == Stub::ExceptionCreated => has_stub = true,
                op::ATHROW if is_unsupported => has_unsupported = true,
                op::ATHROW => has_throw = true,
                op::INVOKEVIRTUAL..=op::INVOKESTATIC => {
                    let called = class.constants.member(instruction.index())?;
                    if !called.class.starts_with('[') || called.class.ends_with(';') {
                        exits |= instruction.is_static_call()
                            && (called.class, called.name) == ("java/lang/System", "exit")
                            && !returns;
                        is_unsupported =
                            creates(class, &instruction, "java/lang/UnsupportedOperationException")?;
                    }
                }
                _ => {}
            }
            is_identity |= (op::IRETURN..=op::ARETURN).contains(&instruction.opcode)
                && !matches!(identity, Identity::Initial | Identity::No);
            identity = identity.after(&instruction, method.access & ACC_STATIC != 0);
            stub = stub.after(class, &instruction)?;
        }
        let throws = has_throw || has_unsupported || has_stub;
        let is_unconditional_thrower = throws && !returns || exits && !branches;
        let is_stub = has_stub && !returns && !has_throw;
        Ok(Self { is_unconditional_thrower, is_stub, is_identity })
    }
}

impl Identity {
    fn after(self, instruction: &Instruction, is_static: bool) -> Self {
        match (instruction.opcode, instruction.register()) {
            (op::IINC, _) => Self::No,
            (_, Some(local)) => match (self, local) {
                (Self::Initial, _) if local > 0 || is_static => Self::ParameterLoaded,
                (Self::ParameterLoaded, 0) if !is_static => Self::ThisLoaded,
                (Self::ThisLoaded, 1..) => Self::SecondLoaded,
                _ => Self::No,
            },
            // Instructions without an operand change nothing.
            (op::NOP..=op::DCONST_1 | op::IALOAD..=op::SALOAD | op::IASTORE..=op::LXOR, _)
            | (op::I2L..=op::DCMPG | op::IRETURN..=op::RETURN | op::INVOKEDYNAMIC, _)
            | (op::ARRAYLENGTH | op::ATHROW | op::MONITORENTER | op::MONITOREXIT, _) => self,
            _ => Self::No,
        }
    }
}

impl Stub {
    fn after(self, class: &ClassFile, instruction: &Instruction) -> Result<Self> {
        if let Some(index) = instruction.loaded_index() {
            let is_stub_text = matches!(
                class.constants.get(index)?,
                Constant::String(text) if class.constants.utf8(*text)? == "Stub!"
            );
            return Ok(if is_stub_text { Self::TextLoaded } else { Self::None });
        }
        let is_created = self == Self::TextLoaded
            && creates(class, instruction, "java/lang/RuntimeException")?;
        Ok(if is_created { Self::ExceptionCreated } else { Self::None })
    }
}

fn creates(class: &ClassFile, instruction: &Instruction, exception: &str) -> Result<bool> {
    if instruction.opcode != op::INVOKESPECIAL {
        return Ok(false);
    }
    let called = class.constants.member(instruction.index())?;
    Ok(called.class == exception && called.name == "<init>")
}

/// `XClass.usesConcurrency`
pub fn uses_concurrency(class: &ClassFile) -> bool {
    let is_concurrent = |instruction: Instruction| match instruction.opcode {
        op::MONITORENTER => true,
        op::INVOKEVIRTUAL..=op::INVOKEINTERFACE => {
            let called = class.constants.member(instruction.index());
            called.is_ok_and(|called| called.class.starts_with("java/util/concurrent"))
        }
        _ => false,
    };
    let has_field = class.fields.iter().any(|field| {
        field.access & ACC_VOLATILE != 0 || field.descriptor.contains("util/concurrent")
    });
    has_field
        || class.methods.iter().any(|method| {
            let bytecode = method.code().map_or(&[][..], |code| &code.bytecode);
            method.access & ACC_SYNCHRONIZED != 0
                || Instructions::new(bytecode).flatten().any(is_concurrent)
        })
}

/// `XClass.hasStubs`
pub fn has_stubs(class: &ClassFile) -> bool {
    class.methods.iter().any(|method| MethodFacts::of(class, method).is_stub)
}

#[cfg(test)]
mod tests {
    use super::{Identity, Instructions};

    fn is_identity(bytecode: &[u8], is_static: bool) -> bool {
        let instructions = Instructions::new(bytecode).map_while(Result::ok);
        let end = instructions.fold(Identity::Initial, |state, i| state.after(&i, is_static));
        !matches!(end, Identity::Initial | Identity::No)
    }

    #[test]
    fn recognizes_methods_that_return_their_parameter() {
        const ILOAD_0: u8 = 0x1A;
        const ILOAD_1: u8 = 0x1B;
        const ICONST_1: u8 = 0x04;
        const IADD: u8 = 0x60;
        assert!(is_identity(&[ILOAD_0], true));
        assert!(!is_identity(&[ILOAD_0], false));
        assert!(is_identity(&[ILOAD_1, ICONST_1, IADD], false));
        assert!(!is_identity(&[ILOAD_0, ILOAD_1, IADD], true));
    }
}
