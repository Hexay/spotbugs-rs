//! Port of `OpcodeStack.sawOpcode`: the effect of each instruction.

use super::constant::{Constant, WrongConstant};
use super::item::{Item, Items};
use super::kind::SpecialKind::*;
use super::machine::OpcodeStack;
use super::math::{compare, double_math, float_math, int_math, long_math};
use super::operands::{At, Result, StackError};
use super::trace;
use crate::classfile::instructions::op;
use crate::java;

impl From<WrongConstant> for StackError {
    fn from(_: WrongConstant) -> Self {
        Self
    }
}

impl OpcodeStack {
    pub(super) fn execute(&mut self, at: &At) {
        if let (true, Ok(register)) = (at.instruction.is_store(), at.register()) {
            self.set_last_update(register, at.pc());
        }
        self.prepare(at);
        self.needs_merge();
        if self.is_top {
            self.encountered_top = true;
        } else {
            match java::catch(|| self.track_booleans(at).and_then(|()| self.apply(at))) {
                Ok(Ok(())) => {}
                Ok(Err(StackError)) => self.fail(),
                Err(exception) => {
                    let message = format!("Error processing opcode {}", at.describe());
                    at.subject.classes.problems.log_exception(message, exception);
                    self.fail();
                }
            }
        }
        trace::instruction(at, self);
    }

    fn apply(&mut self, at: &At) -> Result<()> {
        let opcode = at.opcode();
        let pc = at.pc();
        match opcode {
            op::NOP => {}
            op::ACONST_NULL => self.push(Item::null()),
            op::ICONST_M1..=op::ICONST_5 => {
                self.push(Item::int(i32::from(opcode) - i32::from(op::ICONST_0)));
            }
            op::LCONST_0..=op::LCONST_1 => self.push(Item::long((opcode - op::LCONST_0).into())),
            op::FCONST_0..=op::FCONST_2 => self.push(Item::float((opcode - op::FCONST_0).into())),
            op::DCONST_0..=op::DCONST_1 => self.push(Item::double((opcode - op::DCONST_0).into())),
            op::BIPUSH | op::SIPUSH => self.push(Item::int(at.int_constant())),
            op::LDC..=op::LDC2_W => {
                let (signature, constant) = at.loaded_constant()?;
                self.push(Item::with_constant(signature, Some(constant)));
            }
            0x15..=0x2D => self.load_local(at)?,
            op::IALOAD..=op::SALOAD => self.load_element(opcode, pc)?,
            0x36..=0x4E => self.store_local(at.register()?)?,
            op::IASTORE..=op::SASTORE => self.pop_many(3)?,
            op::POP..=op::SWAP => self.shuffle(opcode)?,
            op::IADD..=op::LXOR => self.arithmetic(opcode, pc)?,
            op::IINC => {
                let value = self.local(at.register()?);
                let sum = int_math(op::IADD, &Item::int(at.int_constant()), &value.borrow(), pc)?;
                self.push(sum);
                self.store_local(at.register()?)?;
            }
            op::I2L..=op::I2S => self.convert(opcode)?,
            op::LCMP..=op::DCMPG => {
                let (rhs, lhs) = (self.pop()?, self.pop()?);
                let results = compare(opcode, &lhs.borrow(), &rhs.borrow())?;
                results.into_iter().for_each(|result| self.push(result));
            }
            op::IFEQ..=op::IFLE => self.compare_with_zero(at)?,
            op::IF_ICMPEQ..=op::IF_ACMPNE => self.compare_two(at)?,
            op::GOTO | op::GOTO_W => {
                self.end_block();
                self.add_jump(pc, at.branch_target()?);
                self.stack.clear();
            }
            op::JSR => self.call_subroutine(at)?,
            op::RET | op::RETURN => self.end_block(),
            op::TABLESWITCH | op::LOOKUPSWITCH => {
                self.end_block();
                self.pop()?;
                let (default, cases) = at.instruction.switch_targets().ok_or(StackError)?;
                self.add_jump(pc, default as i32);
                cases.iter().for_each(|target| self.add_jump(pc, *target as i32));
            }
            op::IRETURN..=op::ARETURN | op::ATHROW => {
                self.end_block();
                self.pop()?;
            }
            op::GETSTATIC => {
                let value = self.loaded_field(at, i32::MAX)?;
                self.push(value);
            }
            op::GETFIELD => {
                let object = self.pop()?.borrow().register;
                let value = self.loaded_field(at, object)?;
                self.push(value);
            }
            op::PUTSTATIC | op::PUTFIELD => {
                self.pop_many(if opcode == op::PUTFIELD { 2 } else { 1 })?;
                self.forget_field(at.found_field()?);
            }
            op::INVOKEVIRTUAL..=op::INVOKEINTERFACE => self.call(at)?,
            op::INVOKEDYNAMIC => self.call_dynamic(at)?,
            op::NEW => {
                let signature = format!("L{};", at.class_operand()?);
                self.push(Item::new(&signature).of_kind(NewlyAllocated));
            }
            op::NEWARRAY | op::ANEWARRAY => {
                let length = self.pop()?.borrow().constant.clone();
                let array = Item::with_constant(&array_signature(at)?, length);
                self.push(array.at_pc(pc).of_kind(NewlyAllocated));
            }
            op::MULTIANEWARRAY => {
                self.pop_many(at.int_constant() as usize)?;
                let array = Item::new(at.class_operand()?);
                self.push(array.at_pc(pc).of_kind(NewlyAllocated));
            }
            op::ARRAYLENGTH => {
                let length = self.pop()?.borrow().constant.clone();
                self.push(Item::with_constant("I", length).of_kind(NonNegative));
            }
            op::CHECKCAST => {
                let item = self.pop()?;
                let signature = type_signature(at.class_operand()?);
                if *item.borrow().signature == *signature {
                    self.push_shared(item);
                } else {
                    let cast = item.borrow().cast(&signature);
                    self.push(cast);
                }
            }
            op::INSTANCEOF => {
                self.pop()?;
                self.push(Item::new("I"));
            }
            op::MONITORENTER | op::MONITOREXIT => drop(self.pop()?),
            op::IFNULL | op::IFNONNULL => self.compare_with_null(at)?,
            _ => return Err(StackError),
        }
        Ok(())
    }

    fn load_local(&mut self, at: &At) -> Result<()> {
        let register = at.register()?;
        let signature = match at.opcode() {
            0x15 | 0x1A..=0x1D => "I",
            0x16 | 0x1E..=0x21 => "J",
            0x17 | 0x22..=0x25 => "F",
            0x18 | 0x26..=0x29 => "D",
            _ => declared_type(at, register).unwrap_or("Ljava/lang/Object;"),
        };
        let mut item = self.local(register).borrow().clone();
        if &*item.signature == "Ljava/lang/Object;" {
            item.signature = signature.into();
        }
        if item.register < 0 {
            item.register = register;
        }
        self.push(item);
        Ok(())
    }

    fn store_local(&mut self, register: i32) -> Result<()> {
        let mut item = self.pop()?.borrow().clone();
        if item.register != register {
            forget_register(&mut self.locals, register);
            forget_register(&mut self.stack, register);
        }
        if item.register == -1 {
            item.register = register;
        }
        self.set_local(register, item.into_ref());
        Ok(())
    }

    fn load_element(&mut self, opcode: u8, pc: i32) -> Result<()> {
        self.pop()?;
        let array = self.pop()?;
        let item = match opcode {
            op::LALOAD => Item::new("J"),
            op::FALOAD => Item::new("F"),
            op::DALOAD => Item::new("D"),
            op::BALOAD => Item::new("I").of_kind(SignedByte),
            op::CALOAD => Item::new("I").of_kind(NonNegative),
            op::AALOAD => match array.borrow().signature.strip_prefix('[') {
                Some(element) => Item::new(element).at_pc(pc),
                None => Item::null(),
            },
            _ => Item::new("I"),
        };
        self.push(item);
        Ok(())
    }

    fn arithmetic(&mut self, opcode: u8, pc: i32) -> Result<()> {
        if matches!(opcode, op::INEG..=op::DNEG) {
            let negated = match self.pop()?.borrow().constant {
                Some(Constant::Int(v)) if opcode == op::INEG => Item::int(v.wrapping_neg()),
                Some(Constant::Long(v)) if opcode == op::LNEG => Item::long(v.wrapping_neg()),
                Some(Constant::Float(v)) if opcode == op::FNEG => Item::float(-v),
                Some(Constant::Double(v)) if opcode == op::DNEG => Item::double(-v),
                _ => Item::new(["I", "J", "F", "D"][usize::from(opcode - op::INEG)]),
            };
            self.push(negated);
            return Ok(());
        }
        let (rhs, lhs) = (self.pop()?, self.pop()?);
        let (lhs, rhs) = (&*lhs.borrow(), &*rhs.borrow());
        // Shifts and bit operations only alternate between int and long.
        let operand_type = if opcode >= op::ISHL { opcode % 2 } else { opcode % 4 };
        self.push(match operand_type {
            0 => int_math(opcode, lhs, rhs, pc)?,
            1 => long_math(opcode, lhs, rhs),
            2 => float_math(opcode, lhs, rhs),
            _ => double_math(opcode, lhs, rhs),
        });
        Ok(())
    }

    fn convert(&mut self, opcode: u8) -> Result<()> {
        let item = self.pop()?;
        let item = item.borrow();
        let kind = item.special_kind;
        self.push(match opcode {
            op::I2B => item.cast("B"),
            op::I2C => item.cast("C"),
            op::I2S => {
                let cast = item.cast("S");
                if kind == NonNegative { cast.of_kind(NotSpecial) } else { cast }
            }
            op::I2L if kind != SignedByte => item.cast("J").of_kind(ResultOfI2L),
            op::I2L | op::F2L | op::D2L => item.cast("J"),
            op::L2I | op::F2I | op::D2I if kind == NotSpecial => {
                item.cast("I").of_kind(ResultOfL2I)
            }
            op::L2I | op::F2I | op::D2I => item.cast("I"),
            op::I2F | op::L2F | op::D2F => match &item.constant {
                Some(constant) => Item::float(constant.to_float()?),
                None => Item::new("F"),
            },
            _ => match &item.constant {
                Some(constant) => Item::double(constant.to_double()?),
                None => Item::new("D"),
            },
        });
        Ok(())
    }
}

fn declared_type<'a>(at: &At<'a>, register: i32) -> Option<&'a str> {
    let pc = at.instruction.pc;
    at.subject.code.local_variables()?.iter().find_map(|variable| {
        let start = usize::from(variable.start_pc);
        let is_live = (start..start + usize::from(variable.length)).contains(&pc);
        (is_live && i32::from(variable.index) == register).then_some(&*variable.descriptor)
    })
}

fn forget_register(items: &mut Items, register: i32) {
    for item in items.iter_mut().flatten() {
        let mut copy = item.borrow().clone();
        if copy.register == register || copy.field_loaded_from_register == register {
            for used in [&mut copy.register, &mut copy.field_loaded_from_register] {
                if *used == register {
                    *used = -1;
                }
            }
            *item = copy.into_ref();
        }
    }
}

fn type_signature(class_name: &str) -> String {
    if class_name.starts_with('[') { class_name.to_owned() } else { format!("L{class_name};") }
}

fn array_signature(at: &At) -> Result<String> {
    if at.opcode() == op::ANEWARRAY {
        return Ok(format!("[{}", type_signature(at.class_operand()?)));
    }
    let element = usize::try_from(at.int_constant() - 4).ok().and_then(|i| "ZCFDBSIJ".get(i..=i));
    element.map(|element| format!("[{element}")).ok_or(StackError)
}
