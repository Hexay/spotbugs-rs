//! Port of `TypeFrameModelingVisitor`, apart from calls.

use super::{Checked, TypeFrame, TypeFrames, Typed};
use crate::analysis::FoundField;
use crate::cfg::{Handle, Instruction, Location, Operand, NULL2Z};
use crate::classfile::instructions::op;
use crate::dataflow::loaded_fields::find_field;
use crate::dataflow::stack_moves::model_move;
use crate::dataflow::{AnalysisError, Knowledge, Result};
use crate::types::{Primitive, Type};

/// What the last instructions tell about a value, for the branch that may follow.
#[derive(Default)]
pub(super) struct Checks {
    /// The last instruction was a branch that depends on the check.
    pub is_followed_by_branch: bool,
    pub checked: Option<Checked>,
    is_check: bool,
}

impl TypeFrames<'_> {
    pub(super) fn run(&self, at: Location, frame: &mut TypeFrame, checks: &mut Checks) -> Result<()> {
        let instruction = self.cfg.code.instruction(at.handle);
        let was_check = std::mem::take(&mut checks.is_check);
        checks.is_followed_by_branch = false;
        match instruction.opcode {
            op::INSTANCEOF => {
                if let Operand::Class { name, .. } = &instruction.operand {
                    self.check(at, 0, Type::of_constant(name), checks);
                }
            }
            op::IFNULL | op::IFNONNULL => {
                if let Some(value) = self.stack_number(at, 0) {
                    checks.checked = Some(Checked { value, kind: Type::Null });
                    checks.is_followed_by_branch = true;
                }
            }
            op::IFEQ | op::IFNE | op::IFGT | op::IFLE => checks.is_followed_by_branch = was_check,
            _ => {}
        }
        if let Some(trace) = &self.trace {
            if self.run_traced(trace, instruction, frame)? {
                return Ok(());
            }
        }
        if instruction.is_call() {
            return self.run_call(at, instruction, frame, checks);
        }
        if self.run_move(at.handle, instruction, frame)? {
            return Ok(());
        }
        match (instruction.opcode, &instruction.operand) {
            (op::ATHROW | op::IINC | op::I2S | op::DNEG | op::FNEG | op::LNEG | op::RET, _) => {}
            (op::CHECKCAST, Operand::Class { name, .. }) => {
                let value = frame.pop()?;
                let is_null = matches!(value.kind, Type::Null);
                push(frame, if is_null { Type::Null } else { Type::of_constant(name) });
            }
            (op::AALOAD, _) => {
                frame.pop()?;
                let array = frame.pop()?;
                push(frame, array.kind.element().unwrap_or(Type::Bottom));
            }
            (op::GETSTATIC | op::GETFIELD, Operand::Member { member, .. }) => {
                consume(frame, instruction)?;
                let field = find_field(member, self.knowledge);
                push(frame, match field {
                    Some(field) => type_of_field(&field, self.knowledge),
                    None => Type::from_descriptor(&member.descriptor),
                });
            }
            (op::NEW, Operand::Class { name, .. }) => push_exact(frame, Type::of_constant(name)),
            (op::NEWARRAY, Operand::Primitive(code)) => {
                consume(frame, instruction)?;
                let element = Primitive::from_array_code(*code).map_or(Type::Bottom, Type::Primitive);
                push_exact(frame, Type::array_of(element, 1));
            }
            (op::ANEWARRAY, Operand::Class { name, .. }) => {
                consume(frame, instruction)?;
                push_exact(frame, Type::array_of(Type::of_constant(name), 1));
            }
            (op::MULTIANEWARRAY, Operand::MultiArray { name, .. }) => {
                consume(frame, instruction)?;
                push_exact(frame, Type::of_constant(name));
            }
            (op::LDC..=op::LDC2_W, Operand::Constant { value, .. }) => {
                let unknown = || AnalysisError::Failed("Unknown or invalid constant type".into());
                push(frame, value.pushed_type().ok_or_else(unknown)?);
            }
            (opcode, _) => {
                consume(frame, instruction)?;
                match result_of(opcode) {
                    Some(kind) => push(frame, kind),
                    None => {
                        for _ in 0..instruction.produced() {
                            push(frame, Type::Bottom);
                        }
                    }
                }
            }
        }
        Ok(())
    }

    /// Only copies of one word stay exact.
    fn run_move(
        &self,
        handle: Handle,
        instruction: &Instruction,
        frame: &mut TypeFrame,
    ) -> Result<bool> {
        let local = instruction.local().map(usize::from);
        match local {
            Some(local) if instruction.is_store() && instruction.consumed() == 1 => {
                let value = frame.pop()?;
                frame.set(local, self.with_declared_type(local, handle, value));
                return Ok(true);
            }
            Some(local) if instruction.is_store() => {
                for slot in [local, local + 1] {
                    let is_exact = frame.get(slot).is_exact;
                    let kind = frame.pop()?.kind;
                    frame.set(slot, Typed { kind, is_exact });
                }
                return Ok(true);
            }
            Some(local) if instruction.is_load() && instruction.produced() == 1 => {
                let value = frame.get(local).clone();
                frame.push(self.with_declared_type(local, handle, value));
                return Ok(true);
            }
            _ => {}
        }
        if !model_move(frame, instruction)? {
            return Ok(false);
        }
        if instruction.opcode != op::DUP {
            let moved = frame.slot_count() - instruction.produced();
            frame.slots_mut()[moved..].iter_mut().for_each(|value| value.is_exact = false);
        }
        Ok(true)
    }

    /// Adds the type parameters that the source code declares for a local variable.
    fn with_declared_type(&self, local: usize, handle: Handle, value: Typed) -> Typed {
        if !value.kind.is_reference() || matches!(value.kind, Type::Generic(_)) {
            return value;
        }
        let position = self.cfg.code.position(handle);
        let declared = self.generic_locals.iter().find(|variable| {
            let start = i32::from(variable.start_pc);
            usize::from(variable.index) == local
                && (start..start + i32::from(variable.length)).contains(&position)
        });
        // TODO: log an error if the signature is malformed.
        let declared = declared.and_then(|v| Type::from_generic(&v.descriptor).ok().flatten());
        Typed { kind: value.kind.with_parameters_of(declared.as_ref()), ..value }
    }

    /// Remembers that the instruction checks the type of the value at `depth`.
    pub(super) fn check(&self, at: Location, depth: usize, kind: Type, checks: &mut Checks) {
        if let Some(value) = self.stack_number(at, depth).filter(|_| kind.is_reference()) {
            checks.checked = Some(Checked { value, kind });
            checks.is_check = true;
        }
    }
}

/// `TypeFrameModelingVisitor.getType`
pub fn type_of_field(field: &FoundField, knowledge: Knowledge) -> Type {
    let declared = Type::from_descriptor(&field.id.descriptor);
    if !declared.is_reference() {
        return declared;
    }
    let trained = knowledge.stored_types.load_type(&field.id, &declared, knowledge.classes);
    let kind = if let Some(trained) = trained {
        trained
    } else {
        let stored = knowledge.fields.value(field);
        if field.is_final() && stored.is_null {
            return Type::Null;
        }
        match &*stored.signature {
            "Ljava/lang/Object;" => declared,
            signature => Type::from_descriptor(signature),
        }
    };
    let class = knowledge.classes.get(&field.id.class).ok();
    let member = class.as_ref().and_then(|class| field.id.find_in(&class.fields));
    match member.and_then(|member| member.source_signature()) {
        Some(signature) if kind.is_object() => {
            kind.with_parameters_of(Type::from_generic(signature).ok().flatten().as_ref())
        }
        _ => kind,
    }
}

/// What an instruction pushes that always pushes the same type.
fn result_of(opcode: u8) -> Option<Type> {
    let primitive = |kind| Some(Type::Primitive(kind));
    let by_operand_kind = |index: u8| match index % 4 {
        0 => Type::INT,
        1 => Type::LONG,
        2 => Type::FLOAT,
        _ => Type::DOUBLE,
    };
    match opcode {
        op::ACONST_NULL => Some(Type::Null),
        op::ICONST_M1..=op::ICONST_5 | op::BIPUSH | op::SIPUSH => Some(Type::INT),
        op::LCONST_0 | op::LCONST_1 => Some(Type::LONG),
        op::FCONST_0..=op::FCONST_2 => Some(Type::FLOAT),
        op::DCONST_0 | op::DCONST_1 => Some(Type::DOUBLE),
        op::IALOAD => Some(Type::INT),
        op::LALOAD => Some(Type::LONG),
        op::FALOAD => Some(Type::FLOAT),
        op::DALOAD => Some(Type::DOUBLE),
        op::BALOAD | op::I2B => primitive(Primitive::Byte),
        op::CALOAD | op::I2C => primitive(Primitive::Char),
        op::SALOAD => primitive(Primitive::Short),
        op::IADD..=op::DNEG => Some(by_operand_kind(opcode - op::IADD)),
        op::ISHL..=op::LXOR => Some(if (opcode - op::ISHL) % 2 == 0 { Type::INT } else { Type::LONG }),
        op::L2I | op::F2I | op::D2I => Some(Type::INT),
        op::I2L | op::F2L | op::D2L => Some(Type::LONG),
        op::I2F | op::L2F | op::D2F => Some(Type::FLOAT),
        op::I2D | op::L2D | op::F2D => Some(Type::DOUBLE),
        op::LCMP..=op::DCMPG | op::ARRAYLENGTH | op::INSTANCEOF => Some(Type::INT),
        op::JSR | op::JSR_W => Some(Type::ReturnAddress),
        NULL2Z.. => Some(Type::Bottom),
        _ => None,
    }
}

pub(super) fn consume(frame: &mut TypeFrame, instruction: &Instruction) -> Result<()> {
    let words = instruction.consumed();
    if words > frame.stack_depth() {
        return Err(AnalysisError::Failed(format!(
            "Stack underflow, {words} needed, {} avail",
            frame.stack_depth()
        )));
    }
    frame.drop_words(words);
    Ok(())
}

/// With the second word of a `long` or a `double`.
pub(super) fn push(frame: &mut TypeFrame, kind: Type) {
    let extra = match kind {
        Type::Primitive(Primitive::Long) => Some(Type::LongExtra),
        Type::Primitive(Primitive::Double) => Some(Type::DoubleExtra),
        _ => None,
    };
    for kind in std::iter::once(kind).chain(extra) {
        frame.push(Typed { kind, is_exact: false });
    }
}

fn push_exact(frame: &mut TypeFrame, kind: Type) {
    frame.push(Typed { kind, is_exact: true });
}
