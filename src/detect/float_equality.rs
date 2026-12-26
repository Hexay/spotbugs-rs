//! Port of `FindFloatEquality`: comparing floating point numbers for equality.

use super::context::ClassContext;
use crate::bugs::{
    BugAccumulator, BugAnnotation, BugReporter, SourceLine, HIGH_PRIORITY, LOW_PRIORITY,
    NORMAL_PRIORITY,
};
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::stack::{Constant, Item, OpcodeStack, SpecialKind};

enum Comparison {
    /// Leaves everything as it was.
    Fine,
    WithNotANumber,
    /// More suspicious comparisons replace the lines found before.
    Suspicious(i32),
}

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    for method in class.methods_with_code() {
        let mut found = BugAccumulator::default();
        let mut lines: Vec<SourceLine> = Vec::new();
        let mut priority = LOW_PRIORITY;
        let mut has_compared = false;
        let mut scan = method.stack_scan();
        while let Some(at) = scan.next()? {
            let pc = at.instruction.pc;
            if !matches!(at.opcode(), op::FCMPL..=op::DCMPG) {
                if has_compared && matches!(at.opcode(), op::IFEQ | op::IFNE) {
                    lines.push(method.source_line_at(pc));
                }
                has_compared = false;
                continue;
            }
            match compare(&scan.stack, priority) {
                Comparison::Fine => {}
                Comparison::WithNotANumber => {
                    let bug = method.bug("FE_TEST_IF_EQUAL_TO_NOT_A_NUMBER", HIGH_PRIORITY);
                    found.add(bug, method.accumulated_line_at(pc), bugs);
                    has_compared = false;
                }
                Comparison::Suspicious(new_priority) => {
                    if new_priority < priority {
                        lines.clear();
                    }
                    priority = new_priority;
                    has_compared = true;
                }
            }
        }
        found.report(bugs);
        if lines.is_empty() {
            continue;
        }
        let mut bug = method.bug("FE_FLOATING_POINT_EQUALITY", priority);
        for line in lines.iter_mut().skip(1) {
            line.role = SourceLine::ANOTHER_INSTANCE_ROLE;
        }
        bug.annotations.extend(lines.into_iter().map(BugAnnotation::SourceLine));
        bugs.report(bug);
    }
    Ok(())
}

/// `priority` is that of the comparisons found so far.
fn compare(stack: &OpcodeStack, priority: i32) -> Comparison {
    if stack.depth() < 2 {
        return Comparison::Fine;
    }
    let (first, second) = (stack.item(0), stack.item(1));
    let (first, second) = (&*first.borrow(), &*second.borrow());
    if first.register == second.register && first.register != -1
        || first.is_initial_parameter && second.is_initial_parameter
        || is_same_field(first, second)
    {
        return Comparison::Fine;
    }
    let number = |item: &Item| item.constant.as_ref().and_then(Constant::number_as_double);
    let (first_value, second_value) = (number(first), number(second));
    if [first_value, second_value].into_iter().flatten().any(f64::is_nan) {
        return Comparison::WithNotANumber;
    }
    if is_imprecise(first, second_value) || is_imprecise(second, first_value) {
        return Comparison::Suspicious(HIGH_PRIORITY);
    }
    if priority == HIGH_PRIORITY
        || first_value.is_some() && second_value.is_some()
        || is_exact(first_value)
        || is_exact(second_value)
    {
        return Comparison::Fine;
    }
    if first_value.is_some() && !second.is_initial_parameter
        || second_value.is_some() && !first.is_initial_parameter
    {
        Comparison::Suspicious(NORMAL_PRIORITY)
    } else if priority == NORMAL_PRIORITY {
        Comparison::Fine
    } else {
        Comparison::Suspicious(priority)
    }
}

fn is_same_field(first: &Item, second: &Item) -> bool {
    first.field().is_some()
        && first.field() == second.field()
        && first.field_loaded_from_register == second.field_loaded_from_register
}

fn is_imprecise(item: &Item, other: Option<f64>) -> bool {
    match item.special_kind {
        SpecialKind::NastyFloatMath => other != Some(0.0),
        SpecialKind::FloatMath => !is_exact(other),
        _ => false,
    }
}

/// Whole numbers can be compared against.
fn is_exact(value: Option<f64>) -> bool {
    value.is_some_and(|value| !value.is_finite() || value.fract() == 0.0)
}
