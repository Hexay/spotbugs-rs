//! Runs the instructions of a method.

use std::rc::Rc;

use super::arithmetic::{binary, is_taken, pop, unary};
use super::classes::{Method, THROWABLE};
use super::stop::{Run, Stop};
use super::value::Value;
use super::{natives, Active, Machine};
use crate::classfile::instructions::{Instruction, Instructions};
use crate::classfile::op::*;
use crate::classfile::{Attribute, ClassFile, Code, Constant, ParseError};

const ACC_NATIVE: u16 = 0x0100;
/// Of methods that call each other. The original has room for thousands.
const MAX_DEPTH: usize = 128;

pub(super) struct Frame<'f> {
    pub file: &'f Rc<ClassFile>,
    pub stack: Vec<Value>,
    locals: Vec<Value>,
}

enum Flow {
    Next,
    Jump(usize),
    Return(Option<Value>),
}

impl Frame<'_> {
    pub fn pop(&mut self) -> Run<Value> {
        pop(&mut self.stack)
    }

    /// The last values on the stack, in their order.
    pub fn pop_many(&mut self, count: usize) -> Run<Vec<Value>> {
        let start = self.stack.len().checked_sub(count);
        let start = start.ok_or_else(|| Stop::unsupported("the stack is empty"))?;
        Ok(self.stack.split_off(start))
    }

    fn store(&mut self, register: u16, value: Value) -> Run<()> {
        *self.local(register)? = value;
        Ok(())
    }

    fn local(&mut self, register: u16) -> Run<&mut Value> {
        let local = self.locals.get_mut(usize::from(register));
        local.ok_or_else(|| Stop::unsupported("there is no such local variable"))
    }

    /// Copies the top `count` words to below the next `below` ones.
    fn duplicate(&mut self, count: usize, below: usize) -> Run<()> {
        let copied = self.pop_words(count)?;
        let skipped = self.pop_words(below)?;
        self.stack.extend(copied.clone().into_iter().chain(skipped).chain(copied));
        Ok(())
    }

    fn pop_words(&mut self, count: usize) -> Run<Vec<Value>> {
        let mut words = 0;
        let mut values = Vec::new();
        while words < count {
            let value = self.pop()?;
            words += if value.is_wide() { 2 } else { 1 };
            values.insert(0, value);
        }
        Ok(values)
    }
}

impl Machine<'_, '_> {
    /// `args` starts with the object that the method belongs to, if it is not static.
    pub(super) fn invoke(&mut self, method: &Method, args: Vec<Value>) -> Run<Option<Value>> {
        match natives::find(&method.class.name, method.member()) {
            Some(native) => native(self, &args),
            None => self.interpret(method, args),
        }
    }

    pub(super) fn interpret(&mut self, method: &Method, args: Vec<Value>) -> Run<Option<Value>> {
        let member = method.member();
        let code = member.attributes.iter().find_map(|attribute| match attribute {
            Attribute::Code(code) => Some(code),
            _ => None,
        });
        let Some(code) = code.filter(|_| !method.has(ACC_NATIVE)) else {
            return Err(Stop::unsupported(format!("{}.{}", method.class.name, member.name)));
        };
        if self.active.len() >= MAX_DEPTH {
            return Err(Stop::unsupported("too many calls"));
        }
        let mut locals = Vec::with_capacity(code.max_locals.into());
        for arg in args {
            let is_wide = arg.is_wide();
            locals.push(arg);
            if is_wide {
                locals.push(Value::Null);
            }
        }
        locals.resize(locals.len().max(code.max_locals.into()), Value::Null);
        let mut frame = Frame { file: &method.file, stack: Vec::new(), locals };
        self.active.push(Active { method: method.clone(), pc: 0 });
        let returned = self.run_code(code, &mut frame);
        self.active.pop();
        returned
    }

    fn run_code(&mut self, code: &Code, frame: &mut Frame) -> Run<Option<Value>> {
        let mut pc = 0;
        loop {
            self.count_step()?;
            if let Some(active) = self.active.last_mut() {
                active.pc = pc;
            }
            let instruction = Instructions::starting_at(&code.bytecode, pc).next();
            let instruction = instruction.unwrap_or(Err(ParseError::UnexpectedEof { offset: pc }))?;
            match self.step(&instruction, frame) {
                Ok(Flow::Next) => pc = instruction.next_pc(),
                Ok(Flow::Jump(target)) => pc = target,
                Ok(Flow::Return(value)) => return Ok(value),
                Err(stop) => {
                    let stop = self.as_thrown(stop);
                    match (self.handler(code, pc, &stop, frame.file)?, stop) {
                        (Some(target), Stop::Thrown(exception)) => {
                            pc = target;
                            frame.stack = vec![Value::Ref(exception)];
                        }
                        (_, stop) => return Err(stop),
                    }
                }
            }
        }
    }

    /// Where the exception is caught.
    fn handler(
        &mut self,
        code: &Code,
        pc: usize,
        stop: &Stop,
        file: &ClassFile,
    ) -> Run<Option<usize>> {
        for handler in &code.handlers {
            if !(usize::from(handler.start_pc)..usize::from(handler.end_pc)).contains(&pc) {
                continue;
            }
            let caught = file.constants.optional_class_name(handler.catch_type)?;
            let caught = caught.unwrap_or(THROWABLE);
            match stop {
                Stop::Thrown(exception) if exception.class.is_subtype(caught) => {
                    return Ok(Some(handler.handler_pc.into()));
                }
                // TODO: make an object of the error, which the original gives to the handler.
                Stop::Linkage { .. } if caught == THROWABLE || caught.ends_with("Error") => {
                    return Err(Stop::unsupported("a linkage error is caught"));
                }
                _ => {}
            }
        }
        Ok(None)
    }

    fn step(&mut self, instruction: &Instruction, frame: &mut Frame) -> Run<Flow> {
        let opcode = instruction.opcode;
        let operand = |at: usize| instruction.operands[at];
        match opcode {
            NOP => {}
            ACONST_NULL => frame.stack.push(Value::Null),
            ICONST_M1..=ICONST_5 => {
                frame.stack.push(Value::Int(i32::from(opcode) - i32::from(ICONST_0)));
            }
            LCONST_0..=LCONST_1 => frame.stack.push(Value::Long((opcode - LCONST_0).into())),
            FCONST_0..=FCONST_2 => frame.stack.push(Value::Float((opcode - FCONST_0).into())),
            DCONST_0..=DCONST_1 => frame.stack.push(Value::Double((opcode - DCONST_0).into())),
            BIPUSH => frame.stack.push(Value::Int((operand(0) as i8).into())),
            SIPUSH => frame.stack.push(Value::Int((instruction.index() as i16).into())),
            LDC | LDC_W | LDC2_W => {
                let index = instruction.loaded_index().unwrap_or_default();
                frame.stack.push(self.constant(frame.file, index)?);
            }
            IINC => {
                let (register, amount) = match instruction.is_wide {
                    true => (instruction.index(), i16::from_be_bytes([operand(2), operand(3)])),
                    false => (operand(0).into(), (operand(1) as i8).into()),
                };
                let value = frame.local(register)?.int()?.wrapping_add(amount.into());
                frame.store(register, Value::Int(value))?;
            }
            RET | JSR | JSR_W => return Err(Stop::unsupported("a subroutine")),
            ILOAD..=ALOAD_3 => {
                let value = frame.local(instruction.register().unwrap_or_default())?.clone();
                frame.stack.push(value);
            }
            ISTORE..=ASTORE_3 => {
                let value = frame.pop()?;
                frame.store(instruction.register().unwrap_or_default(), value)?;
            }
            IALOAD..=SALOAD => {
                let index = frame.pop()?.int()?;
                let value = self.load_element(&frame.pop()?, index)?;
                frame.stack.push(value);
            }
            IASTORE..=SASTORE => {
                let value = frame.pop()?;
                let index = frame.pop()?.int()?;
                self.store_element(&frame.pop()?, index, value)?;
            }
            POP | POP2 => {
                frame.pop_words(usize::from(opcode - POP) + 1)?;
            }
            DUP..=DUP_X2 => frame.duplicate(1, (opcode - DUP).into())?,
            DUP2..=DUP2_X2 => frame.duplicate(2, (opcode - DUP2).into())?,
            SWAP => {
                let mut values = frame.pop_many(2)?;
                values.reverse();
                frame.stack.append(&mut values);
            }
            INEG..=DNEG | I2L..=I2S => {
                let value = unary(opcode, &mut frame.stack)?;
                frame.stack.push(value);
            }
            IADD..=LXOR | LCMP..=DCMPG => {
                let value = binary(opcode, &mut frame.stack)?;
                frame.stack.push(value);
            }
            IFEQ..=IF_ICMPLE => {
                let is_taken = is_taken(opcode, &mut frame.stack)?;
                return Ok(jump_if(is_taken, instruction));
            }
            IF_ACMPEQ | IF_ACMPNE => {
                let is_same = frame.pop()?.is_same(&frame.pop()?);
                return Ok(jump_if(is_same == (opcode == IF_ACMPEQ), instruction));
            }
            IFNULL | IFNONNULL => {
                let is_null = frame.pop()?.reference()?.is_none();
                return Ok(jump_if(is_null == (opcode == IFNULL), instruction));
            }
            GOTO | GOTO_W => return Ok(jump_if(true, instruction)),
            TABLESWITCH | LOOKUPSWITCH => {
                let key = frame.pop()?.int()?;
                let table = instruction.switch_table();
                let (default, cases) = table.ok_or_else(|| Stop::unsupported("a broken switch"))?;
                let case = cases.iter().find(|(case, _)| *case == key);
                let offset = case.map_or(default, |(_, offset)| *offset);
                return Ok(Flow::Jump((instruction.pc as i64 + i64::from(offset)) as usize));
            }
            IRETURN..=ARETURN => return Ok(Flow::Return(Some(frame.pop()?))),
            RETURN => return Ok(Flow::Return(None)),
            ATHROW => return Err(Stop::Thrown(frame.pop()?.object()?.clone())),
            // There is only one thread.
            MONITORENTER | MONITOREXIT => {
                frame.pop()?.object()?;
            }
            GETSTATIC..=PUTFIELD => self.access_field(instruction, frame)?,
            INVOKEVIRTUAL..=INVOKEINTERFACE => self.call(instruction, frame)?,
            INVOKEDYNAMIC => self.call_dynamic(instruction, frame)?,
            _ => self.access_object(instruction, frame)?,
        }
        Ok(Flow::Next)
    }

    fn constant(&mut self, file: &ClassFile, index: u16) -> Run<Value> {
        Ok(match file.constants.get(index)? {
            Constant::Integer(value) => Value::Int(*value),
            Constant::Long(value) => Value::Long(*value),
            Constant::Float(value) => Value::Float(*value),
            Constant::Double(value) => Value::Double(*value),
            Constant::String(text) => self.literal(file.constants.utf8(*text)?)?,
            Constant::Class(name) => {
                let class = self.load(file.constants.utf8(*name)?)?;
                self.mirror(&class)?
            }
            _ => return Err(Stop::unsupported("a constant that is computed")),
        })
    }
}

fn jump_if(is_taken: bool, instruction: &Instruction) -> Flow {
    let target = instruction.branch_target().filter(|_| is_taken);
    target.map_or(Flow::Next, |target| Flow::Jump(target as usize))
}
