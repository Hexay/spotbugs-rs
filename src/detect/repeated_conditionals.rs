//! Port of `RepeatedConditionals`: testing the same condition twice in a row.

use std::collections::HashMap;

use super::context::ClassContext;
use super::method_context::MethodContext;
use crate::analysis::{MemberId, MethodEffect};
use crate::bugs::{BugAnnotation, BugReporter, HIGH_PRIORITY};
use crate::classfile::instructions::{op, Instruction, Instructions};
use crate::classfile::reader::Result;
use crate::dataflow::is_huge;
use crate::stack::{At, OpcodeStack};

/// The instructions that were executed with an empty stack since the last side effect.
#[derive(Default)]
struct Conditions {
    /// Each with the instruction before it.
    starts: Vec<(usize, Option<usize>)>,
    targets: HashMap<usize, i64>,
    last_pc: Option<usize>,
}

/// A condition from its first instruction to its jump.
#[derive(Clone, Copy)]
struct Segment {
    start: usize,
    end: usize,
}

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    for method in class.methods_with_code() {
        let mut conditions = Conditions::default();
        let mut scan = method.stack_scan();
        while let Some(at) = scan.next_instruction()? {
            let pc = at.instruction.pc;
            if !scan.stack.is_top() {
                if has_side_effect(&method, &at)? {
                    conditions = Conditions::default();
                } else if scan.stack.depth() == 0 {
                    conditions.find_repeated(&method, pc, &scan.stack, bugs)?;
                    conditions.starts.push((pc, conditions.last_pc));
                }
                conditions.last_pc = Some(pc);
            }
            if let Some(target) = at.instruction.branch_target() {
                conditions.targets.insert(pc, target);
            }
        }
    }
    Ok(())
}

fn has_side_effect(method: &MethodContext, at: &At) -> Result<bool> {
    let instruction = &at.instruction;
    if instruction.is_call() {
        let called = method.member(instruction)?;
        let effect = &method.class.shared.effects;
        let effect = effect.of(&MemberId::declared(called, instruction.is_static_call()));
        return Ok(matches!(effect, MethodEffect::SideEffect | MethodEffect::ObjectOnly));
    }
    Ok(instruction.is_store()
        || matches!(
            instruction.opcode,
            op::IRETURN..=op::RETURN
                | op::TABLESWITCH
                | op::LOOKUPSWITCH
                | op::INVOKEDYNAMIC
                | op::PUTFIELD
                | op::PUTSTATIC
        ))
}

impl Conditions {
    fn find_repeated(
        &self,
        method: &MethodContext,
        pc: usize,
        stack: &OpcodeStack,
        bugs: &mut BugReporter,
    ) -> Result<()> {
        let count = self.starts.len();
        for n in 1..=count / 2 {
            let (first, _) = self.starts[count - 2 * n];
            let (second, Some(end_of_first)) = self.starts[count - n] else { continue };
            let Some(end_of_second) = self.last_pc else { continue };
            if pc - second != second - first || first == end_of_first {
                continue;
            }
            let first = Segment { start: first, end: end_of_first };
            let second = Segment { start: second, end: end_of_second };
            let Some(is_identical) = self.is_identical(method, first, second, pc) else {
                continue;
            };
            if !does_same(method, first, second, !is_identical)? {
                continue;
            }
            let [first_lines, second_lines] = [first, second]
                .map(|segment| method.source_lines_between(segment.start, segment.end - 1));
            let start = first_lines.lines.0;
            let priority = HIGH_PRIORITY
                + i32::from(start == -1 || start != second_lines.lines.1)
                + i32::from(stack.is_jump_target(second.start as i32))
                + if is_identical { 0 } else { 2 };
            let mut bug = method.bug("RpC_REPEATED_CONDITIONAL_TEST", priority);
            let lines = [first_lines, second_lines].map(BugAnnotation::SourceLine);
            bug.annotations.extend(lines);
            bugs.report(bug);
        }
        Ok(())
    }

    /// Whether the jumps at the ends test the same, and not the opposite. Nothing if they are not
    /// comparable.
    fn is_identical(
        &self,
        method: &MethodContext,
        first: Segment,
        second: Segment,
        pc: usize,
    ) -> Option<bool> {
        let opcode_at = |pc: usize| method.code.bytecode[pc];
        let (first_opcode, second_opcode) = (opcode_at(first.end), opcode_at(second.end));
        let is_same = first_opcode == second_opcode;
        let is_goto = first_opcode == op::GOTO || second_opcode == op::GOTO;
        if is_goto || !is_same && !are_opposite(first_opcode, second_opcode) {
            return None;
        }
        let first_target = *self.targets.get(&first.end)?;
        let second_target = *self.targets.get(&second.end)?;
        if (second.start as i64..=second.end as i64).contains(&first_target) {
            return None;
        }
        Some(first_target == second_target && is_same || first_target == pc as i64 && !is_same)
    }
}

/// `areOppositeBranches`
fn are_opposite(a: u8, b: u8) -> bool {
    match a {
        op::IFEQ..=op::IF_ACMPNE => ((a + 1) ^ 1) == b + 1,
        op::IFNULL => b == op::IFNONNULL,
        op::IFNONNULL => b == op::IFNULL,
        _ => false,
    }
}

/// `compareCode`
fn does_same(
    method: &MethodContext,
    first: Segment,
    second: Segment,
    are_opposite: bool,
) -> Result<bool> {
    let length = first.end - first.start;
    if length != second.end - second.start {
        return Ok(false);
    }
    let MethodContext { class, method: member, code } = *method;
    if is_huge(class.class, member, code.bytecode.len(), class.shared.effort) {
        let bytes = |segment: Segment| &code.bytecode[segment.start..segment.end];
        return Ok(bytes(first) == bytes(second));
    }
    let instructions = Instructions::new(&code.bytecode).collect::<Result<Vec<_>>>()?;
    let from = |pc: usize| instructions.iter().skip_while(move |i| i.pc < pc);
    for (a, b) in from(first.start).zip(from(second.start)) {
        if a.pc >= first.end || b.pc >= second.end {
            return Ok(a.pc >= first.end && b.pc >= second.end);
        }
        let is_same = match (a.branch_target(), b.branch_target()) {
            (Some(to_a), Some(to_b)) => {
                a.opcode == b.opcode && do_same_jump(to_a, to_b, first, second, are_opposite)
            }
            _ => Instruction::does_same(a, b),
        };
        if !is_same {
            return Ok(false);
        }
    }
    Ok(false)
}

fn do_same_jump(a: i64, b: i64, first: Segment, second: Segment, are_opposite: bool) -> bool {
    let [first_start, first_end] = [first.start, first.end].map(|pc| pc as i64);
    let [second_start, second_end] = [second.start, second.end].map(|pc| pc as i64);
    if a == second_start {
        return !are_opposite && b > second_end;
    }
    a == b || (first_start..=first_end).contains(&a) && a - first_start == b - second_start
}
