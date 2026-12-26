//! Which exceptions a block throws, and which of them go over which edge.

use std::rc::Rc;

use super::{TypeFrame, TypeFrames};
use crate::analysis::{Classes, MissingClass};
use crate::cfg::{BlockId, EdgeId, EdgeKind, Handle, Instruction};
use crate::classfile::instructions::op;
use crate::dataflow::{AnalysisError, Knowledge, Result};
use crate::types::{ExceptionSet, Type};

const NULL_POINTER: &str = "NullPointerException";
const ILLEGAL_ACCESS: &str = "IllegalAccessError";
const INCOMPATIBLE: &str = "IncompatibleClassChangeError";
const ABSTRACT: &str = "AbstractMethodError";
const UNSATISFIED: &str = "UnsatisfiedLinkError";
const NEGATIVE_SIZE: &str = "NegativeArraySizeException";

const FIELD_OR_METHOD: &[&str] = &["NoSuchFieldError", ILLEGAL_ACCESS, "NoSuchMethodError"];
const CLASS: &[&str] = &[
    "NoClassDefFoundError",
    "ClassFormatError",
    "VerifyError",
    ABSTRACT,
    "ExceptionInInitializerError",
    ILLEGAL_ACCESS,
];

/// `ExceptionThrower.getExceptions`, all in `java.lang`. `athrow` is a special case.
fn implicit_exceptions(instruction: &Instruction) -> impl Iterator<Item = &'static str> {
    let (common, more): (&[&str], &[&str]) = match instruction.opcode {
        op::ANEWARRAY => (CLASS, &[NEGATIVE_SIZE]),
        op::NEWARRAY => (&[], &[NEGATIVE_SIZE]),
        op::MULTIANEWARRAY => (CLASS, &[ILLEGAL_ACCESS, NEGATIVE_SIZE]),
        op::CHECKCAST => (CLASS, &["ClassCastException"]),
        op::ARRAYLENGTH | op::MONITORENTER | op::MONITOREXIT => (&[], &[NULL_POINTER]),
        op::ATHROW => (&[], &["Throwable"]),
        op::IALOAD..=op::SALOAD | op::IASTORE..=op::SASTORE => {
            (&[], &[NULL_POINTER, "ArrayIndexOutOfBoundsException"])
        }
        op::IDIV | op::LDIV | op::IREM | op::LREM => (&[], &["ArithmeticException"]),
        op::GETFIELD | op::PUTFIELD => (FIELD_OR_METHOD, &[NULL_POINTER, INCOMPATIBLE]),
        op::INVOKEVIRTUAL | op::INVOKESPECIAL => {
            (FIELD_OR_METHOD, &[NULL_POINTER, INCOMPATIBLE, ABSTRACT, UNSATISFIED])
        }
        op::INVOKESTATIC => (FIELD_OR_METHOD, &[UNSATISFIED, INCOMPATIBLE]),
        op::INVOKEINTERFACE | op::INVOKEDYNAMIC => {
            (&[], &[UNSATISFIED, ABSTRACT, ILLEGAL_ACCESS, INCOMPATIBLE])
        }
        _ => (&[], &[]),
    };
    common.iter().chain(more).copied()
}

impl TypeFrames<'_> {
    /// `computeThrownExceptionTypes`: updates the sets of the exception edges of a block.
    pub(super) fn update_thrown(&self, block: BlockId, start: &TypeFrame) -> Result<()> {
        if !self.knowledge.effort.is_accurate() {
            return Ok(());
        }
        let Some(thrower) = self.cfg.block(block).thrower else { return Ok(()) };
        let is_exception = |edge: &EdgeId| self.cfg.edge(*edge).kind.is_exception();
        let edges: Vec<EdgeId> =
            self.cfg.outgoing(block).iter().copied().filter(is_exception).collect();
        if edges.is_empty() {
            return Ok(());
        }
        let mut thrown = self.thrown_by(block, thrower, start)?;
        let mut state = self.state.borrow_mut();
        if let [edge] = edges[..] {
            state.thrown.insert(self.cfg.edge(edge).key(), thrown);
            return Ok(());
        }
        for edge in edges {
            let taken = self.taken_by_edge(edge, &mut thrown);
            state.thrown.insert(self.cfg.edge(edge).key(), taken);
        }
        Ok(())
    }

    fn thrown_by(
        &self,
        block: BlockId,
        thrower: Handle,
        start: &TypeFrame,
    ) -> Result<ExceptionSet> {
        let instruction = self.cfg.code.instruction(thrower);
        let mut thrown = ExceptionSet::new(&self.exceptions);
        for name in implicit_exceptions(instruction) {
            thrown.add(&java_lang(name), false);
        }
        thrown.add(&java_lang("Error"), false);
        if instruction.opcode == op::ATHROW && self.cfg.block(block).contains(thrower) {
            thrown.clear();
            let top = if start.is_valid() {
                if start.stack_depth() == 0 {
                    return Err(AnalysisError::Failed("empty stack".to_owned()));
                }
                Some(&start.peek()?.kind)
            } else {
                None
            };
            match top.filter(|kind| kind.is_object()) {
                Some(kind) => thrown.add(kind, true),
                None => thrown.add(&Type::throwable(), true),
            }
        }
        if instruction.is_call() {
            match declared_exceptions(instruction, self.knowledge) {
                Some(declared) => declared.iter().for_each(|t| thrown.add(t, true)),
                None => thrown.add(&java_lang("Exception"), true),
            }
            thrown.add(&java_lang("RuntimeException"), false);
        }
        Ok(thrown)
    }

    /// Takes the exceptions that the handler catches for sure out of `thrown`.
    fn taken_by_edge(&self, edge: EdgeId, thrown: &mut ExceptionSet) -> ExceptionSet {
        let edge = self.cfg.edge(edge);
        let catches = self.cfg.block(edge.target).catches.as_ref().and_then(Option::as_ref);
        let catches = catches.filter(|_| edge.kind != EdgeKind::UnhandledException);
        let Some(catches) = catches.filter(|kind| !kind.java_equals(&Type::throwable())) else {
            let mut all = ExceptionSet::new(&self.exceptions);
            all.add_all(thrown);
            thrown.clear();
            return all;
        };
        let classes = self.knowledge.classes;
        let mut taken = ExceptionSet::new(&self.exceptions);
        for (exception, is_explicit) in thrown.iter().collect::<Vec<_>>() {
            let is_caught = catches_all(catches, &exception, classes);
            let may_be_caught = match is_caught {
                Ok(false) => classes.is_subtype_of(catches, &exception).unwrap_or(true),
                _ => true,
            };
            if may_be_caught {
                taken.add(&exception, is_explicit);
            }
            if is_caught == Ok(true) {
                thrown.remove(&exception);
            }
        }
        taken
    }
}

fn catches_all(
    catches: &Type,
    exception: &Type,
    classes: &Classes,
) -> std::result::Result<bool, MissingClass> {
    let Type::Exception(several) = catches else { return classes.is_subtype_of(exception, catches) };
    for (caught, _) in several.set.iter() {
        if classes.is_subtype_of(exception, &caught)? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// `Hierarchy2.findDeclaredExceptions`
fn declared_exceptions(call: &Instruction, knowledge: Knowledge) -> Option<Vec<Type>> {
    let called = call.member()?.as_ref();
    let is_static = call.opcode == op::INVOKESTATIC;
    let found = if call.opcode == op::INVOKESPECIAL {
        knowledge.classes.find_declared_method(called.as_ref(), is_static)?
    } else {
        find_called(call, knowledge)?
    };
    Some(found.member().exceptions().iter().map(|name| Type::of_class(name)).collect())
}

/// `Hierarchy2.findInvocationLeastUpperBound`
pub(super) fn find_called(
    call: &Instruction,
    knowledge: Knowledge,
) -> Option<crate::analysis::FoundMethod> {
    let mut called = call.reference()?;
    if called.class.starts_with('[') {
        called.class = "java/lang/Object";
    }
    knowledge.classes.find_invoked_method(called, call.opcode == op::INVOKESTATIC)
}

fn java_lang(name: &str) -> Type {
    Type::Object(Rc::from(format!("java.lang.{name}")))
}
