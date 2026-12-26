//! Port of `IncompatMask`: comparing the result of a bit operation with a value it cannot have.

use std::rc::Rc;

use super::context::ClassContext;
use super::method_context::MethodContext;
use crate::bugs::{
    BugAnnotation, BugInstance, BugReporter, HIGH_PRIORITY, LOW_PRIORITY, NORMAL_PRIORITY,
};
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::stack::{Constant, ItemRef, OpcodeStack};

/// A bit operation whose result was not compared yet.
#[derive(Default)]
struct Operation {
    is_or: bool,
    mask: Option<Constant>,
    compared: Option<Constant>,
    result: Option<ItemRef>,
}

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    for method in class.methods_with_code() {
        let mut operation = Operation::default();
        let mut scan = method.stack_scan();
        while let Some(at) = scan.next()? {
            let opcode = at.opcode();
            let is_equality = match opcode {
                op::IAND | op::LAND | op::IOR | op::LOR => {
                    operation.is_or = matches!(opcode, op::IOR | op::LOR);
                    operation.mask = constant_operand(&scan.stack);
                    scan.finish_instruction();
                    if scan.stack.depth() > 0 {
                        operation.result = Some(scan.stack.item(0));
                    }
                    continue;
                }
                op::LCMP => {
                    if operation.is_operand(2, &scan.stack) {
                        operation.compared = constant_operand(&scan.stack);
                    }
                    continue;
                }
                op::IF_ICMPEQ | op::IF_ICMPNE => {
                    if operation.is_operand(2, &scan.stack) {
                        operation.compared = constant_operand(&scan.stack);
                    }
                    true
                }
                op::IFEQ..=op::IFLE => {
                    if matches!(operation.mask, Some(Constant::Int(_)))
                        && operation.is_operand(1, &scan.stack)
                    {
                        operation.compared = Some(Constant::Int(0));
                    }
                    matches!(opcode, op::IFEQ | op::IFNE)
                }
                _ => continue,
            };
            let (Some(mask), Some(compared)) = (&operation.mask, &operation.compared) else {
                continue;
            };
            let bug = match is_equality {
                true => check_equality(&method, operation.is_or, mask, compared),
                false => check_sign(&method, opcode, mask, compared),
            };
            if let Some(mut bug) = bug {
                let line = method.source_line_at(at.instruction.pc);
                bug.annotations.push(BugAnnotation::SourceLine(line));
                bugs.report(bug);
            }
            operation = Operation { is_or: operation.is_or, ..Operation::default() };
        }
    }
    Ok(())
}

impl Operation {
    /// `checkItem`: forgets the operation if its result is not compared.
    fn is_operand(&mut self, operands: usize, stack: &OpcodeStack) -> bool {
        let is_result = |result| (0..operands).any(|i| Rc::ptr_eq(&stack.item(i), result));
        let found = self.result.as_ref().is_some_and(is_result);
        if !found {
            *self = Self { is_or: self.is_or, ..Self::default() };
        }
        found
    }
}

fn constant_operand(stack: &OpcodeStack) -> Option<Constant> {
    let constant = |offset| stack.item(offset).borrow().constant.clone();
    let number = constant(0).filter(Constant::is_number).or_else(|| constant(1));
    number.filter(|number| matches!(number, Constant::Int(_) | Constant::Long(_)))
}

fn check_equality(
    method: &MethodContext,
    is_or: bool,
    mask: &Constant,
    compared: &Constant,
) -> Option<BugInstance> {
    let (mask_bits, wanted) = (bits(mask), bits(compared));
    let (impossible, kind) = match is_or {
        true => (mask_bits & !wanted, "BIT_IOR"),
        false if mask_bits != 0 || wanted != 0 => (wanted & !mask_bits, "BIT_AND"),
        false => (1, "BIT_AND_ZZ"),
    };
    if impossible == 0 {
        return None;
    }
    let mut bug = method.bug(kind, HIGH_PRIORITY);
    if kind != "BIT_AND_ZZ" {
        bug.annotations.extend([mask, compared].map(|n| BugAnnotation::string(&hex(n))));
    }
    Some(bug)
}

fn check_sign(
    method: &MethodContext,
    opcode: u8,
    mask: &Constant,
    compared: &Constant,
) -> Option<BugInstance> {
    if bits(compared) != 0 {
        return None;
    }
    let flags = flag_bits(mask);
    let has_sign = match mask {
        Constant::Long(_) => flags == i64::MIN,
        _ => flags & i64::from(i32::MIN) != 0,
    };
    let (kind, priority) = if has_sign {
        let is_wrong = matches!(opcode, op::IFLE | op::IFGT);
        ("BIT_SIGNED_CHECK_HIGH_BIT", if is_wrong { HIGH_PRIORITY } else { NORMAL_PRIORITY })
    } else {
        let is_low = flags as u64 >> 12 == 0;
        ("BIT_SIGNED_CHECK", if is_low { LOW_PRIORITY } else { NORMAL_PRIORITY })
    };
    let mut bug = method.bug(kind, priority);
    bug.annotations.push(BugAnnotation::string(&format!("{} ({mask})", hex(mask))));
    Some(bug)
}

fn bits(number: &Constant) -> i64 {
    number.number_as_long().unwrap_or(0)
}

/// The mask, or its complement if that has fewer bits.
fn flag_bits(mask: &Constant) -> i64 {
    let bits = bits(mask);
    let all = if matches!(mask, Constant::Long(_)) { -1 } else { 0xFFFF_FFFF };
    match (bits & all).count_ones() > (!bits & all).count_ones() {
        true => !bits & all,
        false => bits,
    }
}

fn hex(number: &Constant) -> String {
    match number {
        Constant::Long(value) => format!("{value:#x}"),
        number => format!("{:#x}", bits(number) as i32),
    }
}
