//! What the parts of a large stack detector share: the instruction they look at, and the bugs.

use super::method_context::MethodContext;
use crate::bugs::{BugAccumulator, BugAnnotation, BugInstance, BugReporter};
use crate::classfile::reader::Result;
use crate::classfile::MemberRef;
use crate::stack::{At, Constant, OpcodeStack};

/// An instruction with the stack before it.
pub struct Spot<'s, 'c> {
    pub method: &'s MethodContext<'c>,
    pub at: &'s At<'c>,
    pub stack: &'s OpcodeStack,
    /// The last opcode for which the stack was known.
    pub previous: u8,
    /// Unless it is an `invokedynamic` instruction.
    pub called: Option<MemberRef<'c>>,
}

pub struct Found<'a> {
    pub accumulated: BugAccumulator,
    pub bugs: &'a mut BugReporter,
}

impl<'s, 'c> Spot<'s, 'c> {
    pub fn new(
        method: &'s MethodContext<'c>,
        at: &'s At<'c>,
        stack: &'s OpcodeStack,
        previous: u8,
    ) -> Result<Self> {
        let called = at.instruction.is_call().then(|| method.member(&at.instruction)).transpose()?;
        Ok(Self { method, at, stack, previous, called })
    }

    pub fn pc(&self) -> usize {
        self.at.instruction.pc
    }

    /// Whether it is a call with this opcode, class and method name.
    pub fn calls(&self, opcode: u8, class: &str, name: &str) -> bool {
        self.at.opcode() == opcode
            && self.called.is_some_and(|called| (called.class, called.name) == (class, name))
    }

    pub fn bug(&self, kind: &str, priority: i32) -> BugInstance {
        self.method.bug(kind, priority)
    }

    pub fn called_method(&self) -> Result<BugAnnotation> {
        self.method.called_method(self.at, self.stack)
    }

    pub fn line(&self) -> BugAnnotation {
        BugAnnotation::SourceLine(self.method.source_line_at(self.pc()))
    }

    /// The constant value of a stack item.
    pub fn constant(&self, offset: usize) -> Option<Constant> {
        self.stack.item(offset).borrow().constant.clone()
    }

    /// `addValueSource` for a stack item.
    pub fn source_of(&self, offset: usize) -> Option<BugAnnotation> {
        self.method.value_source(&self.stack.item(offset).borrow(), self.pc())
    }
}

impl Found<'_> {
    pub fn accumulate(&mut self, spot: &Spot, bug: BugInstance) {
        self.accumulated.add(bug, spot.method.accumulated_line_at(spot.pc()), self.bugs);
    }

    pub fn report(&mut self, bug: BugInstance) {
        self.bugs.report(bug);
    }
}
