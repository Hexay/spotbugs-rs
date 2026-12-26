use std::cmp::Ordering;

use super::{Found, Spot};
use crate::bugs::{BugAnnotation, HIGH_PRIORITY};
use crate::classfile::instructions::op;
use crate::stack::Constant;

const MATH: &str = "java/lang/Math";

/// `InvalidMinMaxSubDetector`: `Math.min(0, Math.max(100, x))`, which is always 0.
#[derive(Default)]
pub struct Bounds {
    lower: Option<Constant>,
    upper: Option<Constant>,
}

impl Bounds {
    pub fn visit(&mut self, spot: &Spot, found: &mut Found) {
        let Some(name) = [("max", true), ("min", false)]
            .into_iter()
            .find(|(name, _)| spot.calls(op::INVOKESTATIC, MATH, name))
        else {
            return;
        };
        let bound = match (spot.constant(0), spot.constant(1)) {
            (Some(bound), None) | (None, Some(bound)) => bound,
            _ => {
                *self = Self::default();
                return;
            }
        };
        let text = bound.to_string();
        let limit = if name.1 { &mut self.lower } else { &mut self.upper };
        *limit = Some(bound).filter(Constant::is_number);
        let is_nested = || {
            let results = [0, 1].map(|offset| {
                let item = spot.stack.item(offset);
                let item = item.borrow();
                item.returned_by().map(|m| m.class == MATH && matches!(&*m.name, "max" | "min"))
            });
            matches!(results, [Some(true), None] | [None, Some(true)])
        };
        let is_empty = self.lower.as_ref().zip(self.upper.as_ref()).is_some_and(is_above);
        if is_empty && is_nested() {
            let mut bug = spot.bug("DM_INVALID_MIN_MAX", HIGH_PRIORITY);
            bug.annotations.push(BugAnnotation::string(&text));
            found.accumulate(spot, bug);
        }
    }
}

/// Whether the first number is larger. False for different types.
fn is_above((a, b): (&Constant, &Constant)) -> bool {
    let order = match (a, b) {
        (Constant::Int(a), Constant::Int(b)) => a.cmp(b),
        (Constant::Long(a), Constant::Long(b)) => a.cmp(b),
        (Constant::Float(a), Constant::Float(b)) => a.total_cmp(b),
        (Constant::Double(a), Constant::Double(b)) => a.total_cmp(b),
        (Constant::Byte(a), Constant::Byte(b)) => a.cmp(b),
        (Constant::Short(a), Constant::Short(b)) => a.cmp(b),
        _ => return false,
    };
    order == Ordering::Greater
}
