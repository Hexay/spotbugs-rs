//! What a conditional jump compares, read backwards from the jump: `extractCondition`.

use std::rc::Rc;

use super::ranges::Comparison;
use crate::cfg::{BlockId, Cfg, EdgeKind, Handle, Instruction, Loadable, Location, Operand};
use crate::classfile::descriptor::{argument_types, size_of};
use crate::classfile::instructions::op;
use crate::dataflow::{Dataflow, MethodAnalyses, Result, ValueNumber, ValueNumbering};
use crate::detect::context::ACC_STATIC;
use crate::detect::method_context::MethodContext;

pub struct Value {
    pub name: String,
    pub number: ValueNumber,
    pub signature: String,
}

/// A variable compared with a number.
pub struct Condition {
    /// `None` for comparisons of references.
    pub comparison: Option<Comparison>,
    pub value: Value,
    pub number: i64,
}

enum Operation {
    Value(Value),
    Number(i64),
    /// `lcmp`
    LongComparison,
    Other,
}

/// Methods that turn a box into its value.
const UNBOXING: [(&str, &str, &str); 6] = [
    ("java/lang/Integer", "intValue", "()I"),
    ("java/lang/Long", "longValue", "()J"),
    ("java/lang/Short", "shortValue", "()S"),
    ("java/lang/Byte", "byteValue", "()B"),
    ("java/lang/Boolean", "booleanValue", "()Z"),
    ("java/lang/Character", "charValue", "()C"),
];

pub struct Conditions<'s, 'a> {
    method: &'s MethodContext<'a>,
    cfg: &'s Cfg,
    values: Rc<Dataflow<ValueNumbering<'a>>>,
}

impl<'s, 'a> Conditions<'s, 'a> {
    pub fn new(method: &'s MethodContext<'a>, analyses: &'s MethodAnalyses<'a>) -> Result<Self> {
        Ok(Self { method, cfg: &analyses.cfg, values: Rc::clone(analyses.value_numbers()?) })
    }

    /// The condition of the jump at the end of a block.
    pub fn at_end_of(&self, block: BlockId) -> Result<Option<Condition>> {
        let mut rest = Backwards { cfg: self.cfg, block, next: self.cfg.block(block).last() };
        let Some(jump) = rest.next().filter(|(_, jump)| jump.is_if()) else { return Ok(None) };
        let jump = jump.1;
        let comparison = Comparison::of(jump);
        if jump.consumed() == 2 {
            return self.between_two(&mut rest, comparison, "I");
        }
        match self.operation(&mut rest, "I")? {
            Operation::Value(value) => Ok(Some(Condition { comparison, value, number: 0 })),
            Operation::LongComparison => self.between_two(&mut rest, comparison, "J"),
            _ => Ok(None),
        }
    }

    fn between_two(
        &self,
        rest: &mut Backwards,
        comparison: Option<Comparison>,
        signature: &str,
    ) -> Result<Option<Condition>> {
        let second = self.operation(rest, signature)?;
        if !matches!(second, Operation::Value(_) | Operation::Number(_)) {
            return Ok(None);
        }
        Ok(match (self.operation(rest, signature)?, second) {
            (Operation::Value(value), Operation::Number(number)) => {
                Some(Condition { comparison, value, number })
            }
            (Operation::Number(number), Operation::Value(value)) => {
                Some(Condition { comparison: comparison.map(Comparison::swapped), value, number })
            }
            _ => None,
        })
    }

    /// `extractValue`, which only knows simple expressions.
    fn operation(&self, rest: &mut Backwards, default_signature: &str) -> Result<Operation> {
        let block = rest.block;
        let Some((handle, instruction)) = rest.next() else { return Ok(Operation::Other) };
        let renamed = |rest: &mut Backwards, suffix: &str, signature: &str| {
            Ok(match self.operation(rest, default_signature)? {
                Operation::Value(value) => Operation::Value(Value {
                    name: value.name + suffix,
                    signature: signature.to_owned(),
                    ..value
                }),
                _ => Operation::Other,
            })
        };
        match (instruction.opcode, &instruction.operand) {
            (op::LCMP, _) => Ok(Operation::LongComparison),
            (_, Operand::Number(number)) => Ok(Operation::Number((*number).into())),
            (op::LCONST_0 | op::LCONST_1, _) => {
                Ok(Operation::Number((instruction.opcode - op::LCONST_0).into()))
            }
            (op::ICONST_M1..=op::ICONST_5, _) => {
                Ok(Operation::Number(instruction.int_constant().unwrap_or_default().into()))
            }
            (_, Operand::Constant { value: Loadable::Int(number), .. }) => {
                Ok(Operation::Number((*number).into()))
            }
            (_, Operand::Constant { value: Loadable::Long(number), .. }) => {
                Ok(Operation::Number(*number))
            }
            (op::ARRAYLENGTH, _) => renamed(rest, ".length", "I"),
            (op::GETFIELD, Operand::Member { member, .. }) => {
                match renamed(rest, &format!(".{}", member.name), &member.descriptor)? {
                    Operation::Value(value) => {
                        let number = self.value_after(Location { handle, block })?;
                        Ok(Operation::Value(Value { number, ..value }))
                    }
                    other => Ok(other),
                }
            }
            (op::INVOKEVIRTUAL, Operand::Member { member, .. }) => {
                let called = (&*member.class, &*member.name, &*member.descriptor);
                if UNBOXING.contains(&called) {
                    renamed(rest, "", &member.descriptor[2..])
                } else if called == ("java/lang/String", "length", "()I") {
                    renamed(rest, ".length()", "I")
                } else {
                    Ok(Operation::Other)
                }
            }
            _ if instruction.is_load() => {
                let register = instruction.local().unwrap_or_default();
                let (name, signature) = self.variable(register, handle, default_signature);
                let number = self.value_after(Location { handle, block })?;
                Ok(Operation::Value(Value { name, number, signature }))
            }
            _ => Ok(Operation::Other),
        }
    }

    fn value_after(&self, at: Location) -> Result<ValueNumber> {
        self.values.after(at)?.frame.stack_value(0).copied()
    }

    /// Name and type of a local variable.
    fn variable(&self, register: u16, at: Handle, default_signature: &str) -> (String, String) {
        let pc = self.cfg.code.position(at);
        if let Some(variable) = self.method.variable_at(register.into(), pc) {
            return (variable.name.clone(), variable.descriptor.clone());
        }
        let method = self.method.method;
        let mut parameter = 0;
        if method.access & ACC_STATIC == 0 {
            if register == 0 {
                return ("this".to_owned(), format!("L{};", self.method.class.class.name));
            }
            parameter = 1;
        }
        for (index, descriptor) in argument_types(&method.descriptor).enumerate() {
            if parameter == usize::from(register) {
                return (format!("arg{index}"), descriptor.to_owned());
            }
            parameter += size_of(descriptor);
        }
        (format!("local${register}"), default_signature.to_owned())
    }
}

/// `BackIterator`: the instructions before the end of a block, as long as there is only one way
/// to get to them.
struct Backwards<'s> {
    cfg: &'s Cfg,
    /// Where the next instruction is.
    block: BlockId,
    next: Option<Handle>,
}

impl<'s> Backwards<'s> {
    fn is_thrower(&self) -> bool {
        self.cfg.block(self.block).thrower.is_some()
    }

    fn is_first(&self, handle: Handle) -> bool {
        self.cfg.block(self.block).first() == Some(handle)
    }
}

impl<'s> Iterator for Backwards<'s> {
    type Item = (Handle, &'s Instruction);

    fn next(&mut self) -> Option<Self::Item> {
        let handle = self.next?;
        if self.is_first(handle) {
            while let [edge] = self.cfg.incoming(self.block) {
                let edge = self.cfg.edge(*edge);
                if edge.kind != EdgeKind::FallThrough {
                    break;
                }
                self.block = edge.source;
                if !self.is_thrower() {
                    break;
                }
            }
        }
        let is_end = self.is_thrower() || self.is_first(handle);
        self.next = self.cfg.code.previous(handle).filter(|_| !is_end);
        Some((handle, self.cfg.code.instruction(handle)))
    }
}
