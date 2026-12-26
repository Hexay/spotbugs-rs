//! The instructions of a method and everything that points at them, as in BCEL's `MethodGen`.

use std::collections::HashSet;
use std::rc::Rc;

use super::instruction::{Handle, Instruction, InvalidCode, Operand};
use crate::classfile::descriptor::size_of;
use crate::classfile::instructions::{op, Instruction as RawInstruction, Instructions};
use crate::classfile::{Attribute, ClassFile, Code, LocalVariable, Member};

const ACC_STATIC: u16 = 0x0008;

/// What keeps an instruction from being optimized away in BCEL.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) enum Targeter {
    Branch(Handle),
    /// The jump that `simplify` put in the place of the one at this handle.
    ReplacedBranch(Handle),
    Handler(usize),
    Line(usize),
    Local { index: u16, start: Handle, end: Option<Handle>, name: String, descriptor: String },
}

#[derive(Debug, Clone)]
struct Slot {
    position: i32,
    instruction: Instruction,
    targeters: HashSet<Targeter>,
}

/// An entry of the exception table. The end is inclusive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Handler {
    pub start: Handle,
    pub end: Handle,
    pub handler: Handle,
    /// Slashed; `None` catches everything.
    pub catches: Option<Rc<str>>,
}

#[derive(Debug, Clone)]
pub struct MethodCode {
    /// Slashed.
    pub class: Rc<str>,
    pub name: Rc<str>,
    pub descriptor: Rc<str>,
    pub is_static: bool,
    pub max_locals: usize,
    pub handlers: Vec<Handler>,
    slots: Vec<Slot>,
}

impl MethodCode {
    pub fn new(class: &ClassFile, method: &Member, code: &Code) -> Result<Self, InvalidCode> {
        let raw = Instructions::new(&code.bytecode).collect::<Result<Vec<_>, _>>()?;
        if raw.is_empty() {
            return Err(InvalidCode);
        }
        let mut this = Self {
            class: class.name.as_str().into(),
            name: method.name.as_str().into(),
            descriptor: method.descriptor.as_str().into(),
            is_static: method.access & ACC_STATIC != 0,
            max_locals: code.max_locals.into(),
            handlers: Vec::new(),
            slots: Vec::with_capacity(raw.len() + 1),
        };
        for instruction in &raw {
            this.slots.push(Slot {
                position: instruction.pc as i32,
                instruction: Instruction::resolve(instruction, &class.constants, |pc| {
                    find(&raw, pc)
                })?,
                targeters: HashSet::new(),
            });
        }
        this.add_branches();
        this.add_handlers(&raw, code, class)?;
        let mut lines = 0;
        for attribute in &code.attributes {
            match attribute {
                Attribute::LineNumbers(table) => {
                    for (pc, _) in table {
                        if let Some(handle) = find(&raw, (*pc).into()) {
                            this.slots[handle].targeters.insert(Targeter::Line(lines));
                            lines += 1;
                        }
                    }
                }
                Attribute::LocalVariables(table) => this.set_locals(&raw, table),
                _ => {}
            }
        }
        // The nop that stands for the entry of the method. It has no neighbours.
        this.slots.push(Slot {
            position: -1,
            instruction: Instruction::simple(op::NOP),
            targeters: HashSet::new(),
        });
        Ok(this)
    }

    fn add_branches(&mut self) {
        for handle in 0..self.slots.len() {
            let targets: Vec<Handle> = match &self.slots[handle].instruction.operand {
                Operand::Jump(target) => vec![*target],
                Operand::Switch { default, cases } => {
                    cases.iter().map(|case| case.target).chain([*default]).collect()
                }
                _ => continue,
            };
            for target in targets {
                self.slots[target].targeters.insert(Targeter::Branch(handle));
            }
        }
    }

    fn add_handlers(
        &mut self,
        raw: &[RawInstruction],
        code: &Code,
        class: &ClassFile,
    ) -> Result<(), InvalidCode> {
        for (i, entry) in code.handlers.iter().enumerate() {
            let at = |pc: u16| find(raw, pc.into()).ok_or(InvalidCode);
            let end = match usize::from(entry.end_pc) == code.bytecode.len() {
                true => raw.len() - 1,
                false => at(entry.end_pc)?.checked_sub(1).ok_or(InvalidCode)?,
            };
            let catches = class.constants.optional_class_name(entry.catch_type)?;
            let handler = Handler {
                start: at(entry.start_pc)?,
                end,
                handler: at(entry.handler_pc)?,
                catches: catches.map(Rc::from),
            };
            for handle in [handler.start, handler.end, handler.handler] {
                self.slots[handle].targeters.insert(Targeter::Handler(i));
            }
            self.handlers.push(handler);
        }
        Ok(())
    }

    /// A second table replaces the first.
    fn set_locals(&mut self, raw: &[RawInstruction], table: &[LocalVariable]) {
        for slot in &mut self.slots {
            slot.targeters.retain(|targeter| !matches!(targeter, Targeter::Local { .. }));
        }
        for local in table {
            let start = find(raw, local.start_pc.into()).unwrap_or(0);
            let end = find(raw, i64::from(local.start_pc) + i64::from(local.length));
            let targeter = Targeter::Local {
                index: local.index,
                start,
                end,
                name: local.name.clone(),
                descriptor: local.descriptor.clone(),
            };
            for handle in [Some(start), end].into_iter().flatten() {
                self.slots[handle].targeters.insert(targeter.clone());
            }
            let words = usize::from(local.index) + size_of(&local.descriptor);
            self.max_locals = self.max_locals.max(words);
        }
    }

    /// The instruction that stands for the entry of the method.
    pub fn entry(&self) -> Handle {
        self.slots.len() - 1
    }

    pub fn handles(&self) -> std::ops::Range<Handle> {
        0..self.entry()
    }

    pub fn position(&self, handle: Handle) -> i32 {
        self.slots[handle].position
    }

    pub fn instruction(&self, handle: Handle) -> &Instruction {
        &self.slots[handle].instruction
    }

    pub fn next(&self, handle: Handle) -> Option<Handle> {
        (handle + 1 < self.entry()).then_some(handle + 1)
    }

    pub fn previous(&self, handle: Handle) -> Option<Handle> {
        handle.checked_sub(1).filter(|_| handle != self.entry())
    }

    pub(super) fn is_jumped_to(&self, handle: Handle) -> bool {
        let is_jump = |t: &Targeter| matches!(t, Targeter::Branch(_) | Targeter::ReplacedBranch(_));
        self.slots[handle].targeters.iter().any(is_jump)
    }

    pub(super) fn targeter_count(&self, handle: Handle) -> usize {
        self.slots[handle].targeters.len()
    }

    pub(super) fn remove_targeters(&mut self, handle: Handle) {
        self.slots[handle].targeters.clear();
    }

    /// The targets of the old instruction still count as jumped to, as in the original.
    pub(super) fn replace(&mut self, handle: Handle, instruction: Instruction) {
        if let Operand::Jump(target) = instruction.operand {
            self.slots[target].targeters.insert(Targeter::ReplacedBranch(handle));
        }
        self.slots[handle].instruction = instruction;
    }
}

fn find(raw: &[RawInstruction], pc: i64) -> Option<Handle> {
    raw.binary_search_by_key(&pc, |instruction| instruction.pc as i64).ok()
}
