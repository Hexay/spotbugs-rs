use std::rc::Rc;

use super::{Found, Spot};
use crate::analysis::MemberId;
use crate::bugs::NORMAL_PRIORITY;
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::classfile::MemberRef;

const JAVA_5: u16 = 49;

/// Looks for values that are boxed and unboxed at once.
#[derive(Default)]
pub struct Boxing {
    /// Set if the last instruction boxed or unboxed a value.
    conversion: Option<Rc<MemberId>>,
    ternary: Ternary,
}

#[derive(Default, PartialEq)]
enum Ternary {
    #[default]
    Start,
    Unboxed,
    Coerced,
}

impl Boxing {
    pub fn visit(&mut self, spot: &Spot, found: &mut Found) -> Result<()> {
        if spot.method.class.class.major >= JAVA_5 {
            self.find(spot, found)?;
        }
        let is_conversion = spot.called.is_some_and(|called| {
            called.class.starts_with("java/lang/")
                && match spot.at.opcode() {
                    op::INVOKESPECIAL => called.name == "<init>" && called.descriptor.len() == 4,
                    op::INVOKESTATIC => called.name == "valueOf" && called.descriptor.len() == 4,
                    op::INVOKEVIRTUAL => is_unboxing(called),
                    _ => false,
                }
        });
        self.conversion = is_conversion.then(|| spot.at.called_method().ok()).flatten();
        Ok(())
    }

    fn find(&mut self, spot: &Spot, found: &mut Found) -> Result<()> {
        let opcode = spot.at.opcode();
        let conversion = self.conversion.as_deref();
        if let (Some(unboxing), Some(called), op::INVOKEVIRTUAL, op::INVOKESTATIC) =
            (conversion, spot.called, spot.previous, opcode)
        {
            if is_same_box(unboxing, called)
                && is_unboxing(unboxing.as_ref())
                && called.name == "valueOf"
                && called.descriptor.as_bytes()[1] == unboxing.descriptor.as_bytes()[2]
            {
                let mut bug = spot.bug("BX_UNBOXING_IMMEDIATELY_REBOXED", NORMAL_PRIORITY);
                bug.annotations.push(spot.called_method()?);
                found.accumulate(spot, bug);
            }
        }
        self.ternary = match (conversion, spot.called) {
            (Some(boxing), Some(called))
                if spot.previous == op::INVOKESPECIAL && opcode == op::INVOKEVIRTUAL =>
            {
                if is_same_box(boxing, called) && is_unboxing(called) {
                    let is_same =
                        called.descriptor.as_bytes()[2] == boxing.descriptor.as_bytes()[1];
                    let kind = if is_same {
                        "BX_BOXING_IMMEDIATELY_UNBOXED"
                    } else {
                        "BX_BOXING_IMMEDIATELY_UNBOXED_TO_PERFORM_COERCION"
                    };
                    found.accumulate(spot, spot.bug(kind, NORMAL_PRIORITY));
                    Ternary::Unboxed
                } else {
                    Ternary::Start
                }
            }
            (_, Some(called)) if opcode == op::INVOKEVIRTUAL => {
                if called.class.starts_with("java/lang") && is_unboxing(called) {
                    Ternary::Unboxed
                } else {
                    Ternary::Start
                }
            }
            _ if self.ternary == Ternary::Unboxed && (op::L2I..=op::I2S).contains(&opcode) => {
                Ternary::Coerced
            }
            _ => {
                if self.ternary == Ternary::Coerced && opcode == op::GOTO {
                    let kind = "BX_UNBOXED_AND_COERCED_FOR_TERNARY_OPERATOR";
                    found.report(spot.method.bug_at(kind, NORMAL_PRIORITY, spot.pc()));
                }
                Ternary::Start
            }
        };
        Ok(())
    }
}

fn is_same_box(conversion: &MemberId, called: MemberRef) -> bool {
    conversion.class.starts_with("java/lang/") && *conversion.class == *called.class
}

fn is_unboxing(method: MemberRef) -> bool {
    method.name.ends_with("Value") && method.descriptor.len() == 3
}
