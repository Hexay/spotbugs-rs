//! Port of `RedundantConditions`: comparisons with numbers whose result is known.

mod conditions;
mod ranges;
mod walk;

use super::context::{is_synthetic, ClassContext};
use crate::bugs::{
    BugAccumulator, BugAnnotation, BugReporter, SourceLine, StringAnnotation, HIGH_PRIORITY,
    IGNORE_PRIORITY, LOW_PRIORITY, NORMAL_PRIORITY,
};
use crate::cfg::{Handle, Instruction, MethodCode};
use crate::classfile::instructions::op;
use crate::classfile::reader;
use walk::Redundant;

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> reader::Result<()> {
    for method in class.methods_with_code() {
        if is_synthetic(method.method) {
            continue;
        }
        // TODO: log errors other than skipped methods.
        let Ok(analyses) = method.analyses() else { continue };
        let Ok(found) = walk::find(&method, &analyses) else { continue };
        let mut accumulator = BugAccumulator::default();
        for found in found {
            let priority = priority(&analyses.cfg.code, &found);
            let kind =
                if found.is_by_type { "UC_USELESS_CONDITION_TYPE" } else { "UC_USELESS_CONDITION" };
            let mut bug = class.bug_in_method(kind, priority, method.method);
            bug.annotations.push(BugAnnotation::String(StringAnnotation {
                value: without_outer_instance(&found.condition).to_owned(),
                role: StringAnnotation::DEFAULT_ROLE,
            }));
            if found.is_by_type {
                bug.annotations.push(class.type_annotation(found.signature));
            }
            let unreachable = found.dead.filter(|_| found.is_unreachable);
            if let Some(dead) = unreachable.filter(|_| priority == HIGH_PRIORITY) {
                let mut line = method.source_line_of(&analyses.cfg, dead);
                line.role = SourceLine::UNREACHABLE_CODE_ROLE;
                bug.annotations.push(BugAnnotation::SourceLine(line));
            }
            accumulator.add(bug, method.source_line_of(&analyses.cfg, found.at), bugs);
        }
        accumulator.report(bugs);
    }
    Ok(())
}

/// Shortens the names of captured variables.
fn without_outer_instance(condition: &str) -> &str {
    if condition.starts_with("this.this$") {
        return &condition["this.".len()..];
    }
    condition.strip_prefix("this.val$").unwrap_or(condition)
}

fn priority(code: &MethodCode, found: &Redundant) -> i32 {
    let is_reported_elsewhere = match found.signature {
        "I" => [i32::MIN, i32::MAX].map(i64::from).contains(&found.number),
        "C" => found.number <= 0,
        "B" => !(i64::from(i8::MIN)..i64::from(i8::MAX)).contains(&found.number),
        _ => false,
    };
    if found.is_by_type && is_reported_elsewhere {
        return IGNORE_PRIORITY;
    }
    let is_boolean = found.signature == "Z";
    if !found.is_unreachable {
        return if found.is_border || is_boolean { LOW_PRIORITY } else { NORMAL_PRIORITY };
    }
    let Some((value, consumer)) = converted_value(code, found) else { return HIGH_PRIORITY };
    if consumer.is_some_and(is_arithmetic) {
        return HIGH_PRIORITY;
    }
    if is_boolean {
        return IGNORE_PRIORITY;
    }
    let called = consumer.filter(|consumer| consumer.is_call()).and_then(Instruction::reference);
    let expected = match called.map(|called| called.name) {
        Some("assertTrue" | "checkArgument" | "isLegal" | "isTrue") => true,
        Some("assertFalse" | "isFalse") => false,
        _ => return if found.is_border { LOW_PRIORITY } else { NORMAL_PRIORITY },
    };
    match (value == expected, found.is_border) {
        (true, true) => IGNORE_PRIORITY,
        (true, false) => LOW_PRIORITY,
        (false, _) => HIGH_PRIORITY,
    }
}

/// For `condition ? 1 : 0` and the opposite: the result, and what uses it if that is known.
fn converted_value<'c>(
    code: &'c MethodCode,
    found: &Redundant,
) -> Option<(bool, Option<&'c Instruction>)> {
    let (dead, live) = (found.dead?.handle, found.live?.handle);
    let constant = |handle| code.instruction(handle).int_constant();
    let value = match (constant(dead)?, constant(live)?) {
        (0, 1) => true,
        (1, 0) => false,
        _ => return None,
    };
    let (after_dead, after_live) = (code.next(dead)?, code.next(live)?);
    let (middle, after) = if code.next(after_dead) == Some(live) {
        (after_dead, after_live)
    } else if code.next(after_live) == Some(dead) {
        (after_live, after_dead)
    } else {
        return None;
    };
    let jump = code.instruction(middle);
    let joins = jump.opcode == op::GOTO && jump.target() == Some(after);
    joins.then(|| (value, consumer(code, after)))
}

fn is_arithmetic(instruction: &Instruction) -> bool {
    let arithmetic = [op::IADD, op::ISUB, op::IMUL, op::ISHR, op::ISHL, op::IUSHR];
    arithmetic.contains(&instruction.opcode)
}

/// `getConsumer`: what uses the value that is on the stack at `start`.
fn consumer(code: &MethodCode, start: Handle) -> Option<&Instruction> {
    let mut depth = 1;
    let mut next = Some(start);
    while let Some(handle) = next {
        let instruction = code.instruction(handle);
        depth -= instruction.consumed() as i32;
        if depth <= 0 {
            return Some(instruction);
        }
        depth += instruction.produced() as i32;
        next = if instruction.is_goto() {
            instruction.target()
        } else if instruction.is_branch() && !instruction.is_if() {
            return None;
        } else {
            code.next(handle)
        };
    }
    None
}
