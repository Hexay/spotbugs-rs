//! What detectors with a dataflow analysis need besides the analysis itself.

use std::rc::Rc;

use super::context::{is_synthetic, ClassContext, ACC_PRIVATE};
use super::method_context::{line_table, MethodContext};
use crate::bugs::{
    BugAnnotation, BugInstance, LocalVariableAnnotation, SourceLine, StringAnnotation,
};
use crate::cfg::{Cfg, Location};
use crate::classfile::instructions::{op, Instructions};
use crate::classfile::descriptor::{argument_types, size_of};
use crate::classfile::{reader, Member, MemberRef};
use crate::dataflow::{Frame, MethodAnalyses, Result, ValueFrame, ValueNumber};
use crate::stack::OpcodeStack;

impl<'a> ClassContext<'a> {
    pub fn analyses(&self, method: &'a Member) -> Result<Rc<MethodAnalyses<'a>>> {
        // SAFETY: a context keeps its class and what is shared, and borrows both.
        unsafe { self.analysis_cache.analyses(self.class, method, self.shared.knowledge()) }
    }
}

impl<'a> MethodContext<'a> {
    pub fn analyses(&self) -> Result<Rc<MethodAnalyses<'a>>> {
        self.class.analyses(self.method)
    }

    /// Asks for the CFG where the original does without need, which throws if classes are broken.
    pub fn check_cfg(&self) {
        if self.class.shared.classes.has_broken() {
            let _ = self.analyses();
        }
    }

    pub fn has_opcode(&self, opcodes: &[u8]) -> bool {
        let mut instructions = Instructions::new(&self.code.bytecode).flatten();
        instructions.any(|instruction| opcodes.contains(&instruction.opcode))
    }

    /// `addClassAndMethod(JavaClass, Method)`, which does not care about access methods.
    pub fn plain_bug(&self, kind: &str, priority: i32) -> BugInstance {
        let bug = self.class.bug_in_entire_method(kind, priority, self.method);
        mark_generated(bug, !self.class.is_user_generated_method(self.method))
    }

    /// `addClassAndMethod(MethodGen, String)`. It overlooks `Generated` annotations and takes the
    /// number of instructions for the length of the bytecode.
    pub fn method_gen_bug(&self, kind: &str, priority: i32, cfg: &Cfg) -> BugInstance {
        let mut bug = self.class.bug(kind, priority);
        let ends = line_table(self.code).and_then(|table| table.first().zip(table.last()));
        let lines = ends.map_or((-1, -1), |(a, b)| (i32::from(a.1), i32::from(b.1)));
        let count = cfg.code.handles().len() as i32;
        let mut method = self.class.method_annotation(self.method);
        method.source_lines = Some(self.class.source_line(lines, (0, count - 1)));
        bug.annotations.push(BugAnnotation::Method(method));
        let is_lambda = self.method.access & ACC_PRIVATE != 0;
        mark_generated(bug, is_synthetic(self.method) && !is_lambda)
    }

    pub fn source_line_of(&self, cfg: &Cfg, at: Location) -> SourceLine {
        match cfg.code.position(at.handle) {
            // Before the first instruction, where the original finds no line.
            pc @ ..0 => self.class.source_line((-1, -1), (pc, pc)),
            pc => self.source_line_at(pc as usize),
        }
    }

    /// `ValueNumberSourceInfo.findLocalAnnotationFromValueNumber`
    pub fn local_with_value(
        &self,
        cfg: &Cfg,
        at: Location,
        value: ValueNumber,
        frame: &Frame<ValueNumber>,
    ) -> Option<LocalVariableAnnotation> {
        let previous = cfg.code.previous(at.handle).filter(|_| frame.is_valid())?;
        let local = (0..frame.locals()).find(|local| *frame.get(*local) == value)?;
        let [before, pc] = [previous, at.handle].map(|handle| cfg.code.position(handle));
        Some(self.local_variable(local as i32, before, pc))
    }

    /// `ValueNumberSourceInfo.findAnnotationFromValueNumber` with the role `VALUE_OF`.
    pub fn annotation_of_value(
        &self,
        cfg: &Cfg,
        at: Location,
        value: ValueNumber,
        frame: &ValueFrame,
    ) -> Option<BugAnnotation> {
        if cfg.code.instruction(at.handle).opcode == op::ACONST_NULL {
            let role = StringAnnotation::NONSTRING_CONSTANT_ROLE;
            return Some(BugAnnotation::string_with_role("null", role));
        }
        let local = self.local_with_value(cfg, at, value, &frame.frame).map(|local| {
            let role = LocalVariableAnnotation::VALUE_OF_ROLE;
            BugAnnotation::LocalVariable(LocalVariableAnnotation { role, ..local })
        });
        if local.as_ref().is_some_and(BugAnnotation::is_significant) {
            return local;
        }
        let field = frame.loads.source(value).map(|load| self.class.loaded_field(&load.field.id));
        field.map(BugAnnotation::Field).or(local)
    }

    /// `BugInstance.getSourceForTopStackValue`
    pub fn top_value_source(
        &self,
        analyses: &MethodAnalyses,
        at: Location,
    ) -> reader::Result<Option<BugAnnotation>> {
        let stack = self.stack_at(analyses.cfg.code.position(at.handle))?;
        Ok(stack.and_then(|stack| self.some_source(analyses, at, &stack, 0)))
    }

    /// `addSomeSourceForTopTwoStackValues`
    pub fn top_two_sources(
        &self,
        analyses: &MethodAnalyses,
        at: Location,
    ) -> reader::Result<Vec<BugAnnotation>> {
        let Some(stack) = self.stack_at(analyses.cfg.code.position(at.handle))? else {
            return Ok(Vec::new());
        };
        let [lower, top] = [1, 0].map(|depth| self.some_source(analyses, at, &stack, depth));
        let lower = lower.filter(|lower| !top.as_ref().is_some_and(|top| top.is_equal(lower)));
        Ok(top.into_iter().chain(lower).collect())
    }

    /// `OpcodeStackScanner.getStackAt`; `None` for code that is never reached.
    fn stack_at(&self, pc: i32) -> reader::Result<Option<OpcodeStack>> {
        let mut scan = self.stack_scan();
        while let Some(at) = scan.next()? {
            if at.pc() == pc {
                return Ok(Some(scan.stack));
            }
        }
        Ok(None)
    }

    /// `BugInstance.getSomeSource`
    fn some_source(
        &self,
        analyses: &MethodAnalyses,
        at: Location,
        stack: &OpcodeStack,
        depth: usize,
    ) -> Option<BugAnnotation> {
        if stack.is_top() {
            return None;
        }
        let fact = analyses.value_numbers().and_then(|numbers| numbers.at(at));
        let known = fact.ok().filter(|fact| fact.frame.is_valid()).and_then(|fact| {
            let value = *fact.frame.stack_value(depth).ok()?;
            let is_class = value.has_flag(ValueNumber::CLASS_OBJECT);
            if is_class { None } else { self.annotation_of_value(&analyses.cfg, at, value, &fact) }
        });
        let pc = analyses.cfg.code.position(at.handle) as usize;
        known.or_else(|| self.value_source(&stack.item(depth).borrow(), pc))
    }
}

/// `Frame.getArgument`, for an argument of one word.
pub fn argument<'f, V: Clone>(
    frame: &'f Frame<V>,
    called: MemberRef,
    index: usize,
) -> Result<&'f V> {
    frame.stack_value(argument_types(called.descriptor).skip(index + 1).map(size_of).sum())
}

fn mark_generated(mut bug: BugInstance, is_generated: bool) -> BugInstance {
    if is_generated {
        bug.priority += 2;
        bug.properties.insert("FOUND_IN_SYNTHETIC_METHOD", "true".to_owned());
    }
    bug
}
