//! Which methods a call may run, by the type of its object. The original has two ways to find them.

use super::thrown::find_called;
use super::{TypeFrame, TypeFrames};
use crate::analysis::{FoundMethod, MissingClass};
use crate::cfg::Instruction;
use crate::classfile::instructions::op;
use crate::classfile::MemberRef;
use crate::dataflow::Knowledge;
use crate::types::Type;

const OBJECT: &str = "java/lang/Object";

/// Slashed name and whether it can be a subtype. `None` if there is no class to look in.
fn receiver(call: &Instruction, frame: &TypeFrame) -> Option<(String, bool)> {
    if !frame.is_valid() {
        return None;
    }
    if call.opcode == op::INVOKESPECIAL {
        return Some((call.member()?.class.clone(), false));
    }
    let depth = call.consumed() - 1;
    let object = frame.stack_value(depth).ok()?;
    // The original takes the depth in the stack for the number of a slot.
    let is_exact = frame.slots().get(depth).is_some_and(|value| value.is_exact);
    match &object.kind {
        array @ Type::Array(..) => Some((array.descriptor(), false)),
        kind => Some((kind.class_name()?.replace('.', "/"), !is_exact)),
    }
}

impl TypeFrames<'_> {
    /// `Hierarchy2.resolveMethodCallTargets`
    pub fn call_targets(&self, call: &Instruction, frame: &TypeFrame) -> Vec<FoundMethod> {
        let Knowledge { classes, subtypes, .. } = self.knowledge;
        if call.opcode == op::INVOKESTATIC {
            return find_called(call, self.knowledge).into_iter().collect();
        }
        let Some(called) = call.member() else { return Vec::new() };
        let Some((class, can_be_subtype)) = receiver(call, frame) else { return Vec::new() };
        if class.starts_with('[') && call.opcode != op::INVOKESPECIAL {
            let called = MemberRef { class: OBJECT, ..(**called).as_ref() };
            return classes.find_declared_method(called, false).into_iter().collect();
        }
        let called = MemberRef { class: &class, ..(**called).as_ref() };
        classes.call_targets(called, can_be_subtype, subtypes)
    }

    /// `Hierarchy.resolveMethodCallTargets`
    pub fn concrete_call_targets(
        &self,
        call: &Instruction,
        frame: &TypeFrame,
    ) -> Result<Vec<FoundMethod>, MissingClass> {
        let Knowledge { classes, subtypes, .. } = self.knowledge;
        let Some(called) = call.member() else { return Ok(Vec::new()) };
        let called = (**called).as_ref();
        if call.opcode == op::INVOKESTATIC {
            return Ok(classes.concrete_method(called)?.into_iter().collect());
        }
        let Some((class, can_be_subtype)) = receiver(call, frame) else { return Ok(Vec::new()) };
        classes.concrete_targets(MemberRef { class: &class, ..called }, can_be_subtype, subtypes)
    }
}
