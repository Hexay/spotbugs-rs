//! What a detector can ask about the method it visits.

use super::context::ClassContext;
use crate::analysis::FoundField;
use crate::bugs::{BugAnnotation, BugInstance, SourceLine};
use crate::classfile::instructions::{op, Instruction, Instructions};
use crate::classfile::reader::Result;
use crate::classfile::{Attribute, Code, Member, MemberRef};
use crate::java::{hash_all, string_hash, JavaHash};
use crate::stack::{argument_count, At, OpcodeStack, StackScan, Subject};

/// How BCEL tells the methods of a class apart in hash tables.
#[derive(Clone, PartialEq, Eq)]
pub struct MethodKey {
    name: String,
    descriptor: String,
}

impl From<&Member> for MethodKey {
    fn from(method: &Member) -> Self {
        Self { name: method.name.clone(), descriptor: method.descriptor.clone() }
    }
}

impl JavaHash for MethodKey {
    fn java_hash(&self) -> i32 {
        hash_all(&[string_hash(&self.descriptor), string_hash(&self.name)])
    }
}

pub struct MethodContext<'a> {
    pub class: &'a ClassContext<'a>,
    pub method: &'a Member,
    pub code: &'a Code,
}

impl<'a> MethodContext<'a> {
    pub fn stack_subject(&self) -> Subject<'a> {
        let shared = self.class.shared;
        Subject {
            class: self.class.class,
            method: self.method,
            code: self.code,
            classes: &shared.classes,
            known: &shared.stack,
        }
    }

    pub fn instructions(&self) -> Instructions<'a> {
        Instructions::new(&self.code.bytecode)
    }

    /// The field or method that an instruction refers to.
    pub fn member(&self, instruction: &Instruction) -> Result<MemberRef<'a>> {
        self.class.class.constants.member(instruction.index())
    }

    /// `getXFieldOperand`
    pub fn found_field(&self, instruction: &Instruction) -> Result<Option<FoundField>> {
        let is_static = matches!(instruction.opcode, op::GETSTATIC | op::PUTSTATIC);
        Ok(self.class.shared.classes.find_field(self.member(instruction)?, is_static))
    }

    /// `getNextOpcode`
    pub fn opcode_after(&self, instruction: &Instruction) -> Option<u8> {
        self.code.bytecode.get(instruction.next_pc()).copied()
    }

    /// The instructions with the operand stack before each of them.
    pub fn stack_scan(&self) -> StackScan<'a> {
        StackScan::new(self.stack_subject())
    }

    /// Simulates the stack for its effect on later detectors, which see what is known about jumps.
    pub fn run_stack(&self) -> Result<()> {
        let mut scan = self.stack_scan();
        while scan.next()?.is_some() {}
        Ok(())
    }

    /// `MethodAnnotation.fromCalledMethod` for detectors with a stack: names the type that the
    /// receiver is known to have.
    pub fn called_method(&self, at: &At, stack: &OpcodeStack) -> Result<BugAnnotation> {
        let mut called = self.class.class.constants.member(at.instruction.index())?;
        let is_static = at.opcode() == op::INVOKESTATIC;
        let arguments = argument_count(called.descriptor);
        let has_receiver = !is_static && stack.depth() > arguments;
        let signature = has_receiver.then(|| stack.item(arguments).borrow().signature.clone());
        let receiver = signature.as_deref().and_then(|s| s.strip_prefix('L')?.strip_suffix(';'));
        called.class = receiver.unwrap_or(called.class);
        Ok(BugAnnotation::Method(self.class.called_method(called, is_static)))
    }

    /// `a.b.C.method : (Ljava.lang.String;)V`
    pub fn fully_qualified_name(&self) -> String {
        let signature = self.method.descriptor.replace('/', ".");
        format!("{}.{} : {signature}", self.class.class_name, self.method.name)
    }

    /// A bug with class and method.
    pub fn bug(&self, kind: &str, priority: i32) -> BugInstance {
        let mut bug = BugInstance::new(kind, priority);
        self.class.add_class_and_method(self.method, &mut bug);
        bug
    }

    /// A bug with class, method and the source line of one instruction.
    pub fn bug_at(&self, kind: &str, priority: i32, pc: usize) -> BugInstance {
        let mut bug = self.bug(kind, priority);
        self.add_line(pc, &mut bug);
        bug
    }

    pub fn add_line(&self, pc: usize, bug: &mut BugInstance) {
        bug.annotations.push(BugAnnotation::SourceLine(self.source_line_at(pc)));
    }

    /// The line that `BugAccumulator` gives a bug at an instruction. In an access method that is
    /// its first caller, whose method annotation shares the object.
    pub fn accumulated_line_at(&self, pc: usize) -> SourceLine {
        let caller = self.class.callers(self.method).first();
        let line = caller.and_then(|(_, method)| method.source_lines.clone());
        line.map_or_else(
            || self.source_line_at(pc),
            |line| SourceLine { is_repeated: line.is_unknown(), ..line },
        )
    }

    pub fn line_numbers(&self) -> Option<&[(u16, u16)]> {
        line_table(self.code)
    }

    pub fn source_line_at(&self, pc: usize) -> SourceLine {
        self.source_lines_between(pc, pc)
    }

    /// `SourceLineAnnotation.fromVisitedInstructionRange`
    pub fn source_lines_between(&self, start: usize, end: usize) -> SourceLine {
        let line = |pc| line_table(self.code).map_or(-1, |table| line_at(table, pc));
        self.class.source_line((line(start), line(end)), (start as i32, end as i32))
    }
}

/// BCEL uses the first table when a method has several.
pub fn line_table(code: &Code) -> Option<&[(u16, u16)]> {
    code.attributes.iter().find_map(|a| match a {
        Attribute::LineNumbers(lines) => Some(lines.as_slice()),
        _ => None,
    })
}

/// Port of BCEL's `LineNumberTable.getSourceLine`, whose binary search assumes a sorted table.
pub fn line_at(table: &[(u16, u16)], pc: usize) -> i32 {
    let (mut low, mut high) = (0i32, table.len() as i32 - 1);
    let mut nearest: Option<(usize, u16)> = None;
    while low <= high {
        let middle = (low + high) / 2;
        let (start, line) = table[middle as usize];
        let start = usize::from(start);
        if start == pc {
            return line.into();
        }
        if pc < start {
            high = middle - 1;
        } else {
            low = middle + 1;
        }
        if start < pc && nearest.map_or(true, |(best, _)| start > best) {
            nearest = Some((start, line));
        }
    }
    nearest.map_or(-1, |(_, line)| line.into())
}
