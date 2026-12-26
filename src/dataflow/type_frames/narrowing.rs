//! Port of `handleInstanceOfBranch`: what a branch on `instanceof` tells about types.

use super::{Checked, TypeFrame, TypeFrames, Typed};
use crate::analysis::{Classes, MissingClass};
use crate::cfg::{EdgeId, EdgeKind};
use crate::classfile::instructions::op;
use crate::types::Type;

const ACC_FINAL: u16 = 0x0010;
const ACC_INTERFACE: u16 = 0x0200;

impl TypeFrames<'_> {
    /// `fact` is what the block ends with, `changed` what goes over the edge so far.
    pub(super) fn narrow(&self, edge: EdgeId, fact: &TypeFrame, changed: &mut TypeFrame) {
        let Some(numbers) = &self.numbers else { return };
        let edge = self.cfg.edge(edge);
        let state = self.state.borrow();
        let Some(Some(Checked { value, kind })) = state.checked.get(&edge.source) else { return };
        let target = &numbers.start(edge.target).frame;
        let Some(branch) = self.cfg.block(edge.source).last().filter(|_| target.is_valid()) else {
            return;
        };
        let is_of_kind = match (edge.kind, self.cfg.code.instruction(branch).opcode) {
            (EdgeKind::IfCmp, op::IFNE | op::IFGT | op::IFNULL) => true,
            (EdgeKind::FallThrough, op::IFEQ | op::IFLE | op::IFNONNULL) => true,
            _ if matches!(kind, Type::Null) => return,
            _ => false,
        };
        for (slot, (typed, number)) in fact.slots().iter().zip(target.slots()).enumerate() {
            if number != value || !typed.kind.is_reference() {
                continue;
            }
            let classes = self.knowledge.classes;
            match narrowed(&typed.kind, kind, is_of_kind, classes) {
                Ok(Narrowed::Unchanged) => {}
                // A handler's stack is shorter than that of the block.
                Ok(Narrowed::To(kind)) if slot < changed.slot_count() => {
                    let is_exact = changed.get(slot).is_exact;
                    changed.set(slot, Typed { kind, is_exact });
                }
                Ok(Narrowed::To(_)) => {}
                Ok(Narrowed::Impossible) => {
                    changed.set_top();
                    return;
                }
                Err(missing) => return classes.problems.miss_anywhere(missing),
            }
        }
    }
}

enum Narrowed {
    Unchanged,
    To(Type),
    Impossible,
}

fn narrowed(
    known: &Type,
    checked: &Type,
    is_of_kind: bool,
    classes: &Classes,
) -> Result<Narrowed, MissingClass> {
    let is_guaranteed = classes.is_subtype_of(known, checked)?;
    Ok(match (is_guaranteed, is_of_kind) {
        (true, true) | (false, false) => Narrowed::Unchanged,
        (true, false) => Narrowed::Impossible,
        (false, true) if can_be(known, checked, classes)? => Narrowed::To(checked.clone()),
        (false, true) => Narrowed::Impossible,
    })
}

fn can_be(known: &Type, checked: &Type, classes: &Classes) -> Result<bool, MissingClass> {
    if matches!(checked, Type::Null) || classes.is_subtype_of(checked, known)? {
        return Ok(true);
    }
    match (checked.class_name(), known.class_name()) {
        (Some(a), Some(b)) => can_have_both(&a.replace('.', "/"), &b.replace('.', "/"), classes),
        _ => Ok(false),
    }
}

/// `Analyze.deepInstanceOf` for two classes, as far as it matters whether the result is 0.
fn can_have_both(a: &str, b: &str, classes: &Classes) -> Result<bool, MissingClass> {
    let (first, second) = (classes.get(a)?, classes.get(b)?);
    if a == b || b == "java/lang/Object" || classes.is_instance(a, b)? || classes.is_instance(b, a)? {
        return Ok(true);
    }
    let has = |flag: u16| (first.access | second.access) & flag != 0;
    Ok(!has(ACC_FINAL) && has(ACC_INTERFACE))
}
