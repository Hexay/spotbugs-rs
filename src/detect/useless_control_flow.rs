//! Port of `FindUselessControlFlow`: conditional jumps to the next instruction.

use super::context::ClassContext;
use super::method_context::{line_at, MethodContext};
use crate::bugs::{BugAccumulator, BugReporter, HIGH_PRIORITY, LOW_PRIORITY, NORMAL_PRIORITY};
use crate::classfile::instructions::Instructions;
use crate::classfile::reader::Result;

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    for method in class.methods_with_code() {
        let mut found = BugAccumulator::default();
        for instruction in Instructions::new(&method.code.bytecode) {
            let instruction = instruction?;
            let next = instruction.next_pc();
            if !instruction.is_if() || instruction.branch_target() != Some(next as i64) {
                continue;
            }
            let priority = priority(&method, instruction.pc, next);
            let kind = if priority == HIGH_PRIORITY {
                "UCF_USELESS_CONTROL_FLOW_NEXT_LINE"
            } else {
                "UCF_USELESS_CONTROL_FLOW"
            };
            let line = method.accumulated_line_at(instruction.pc);
            found.add(method.bug(kind, priority), line, bugs);
        }
        found.report(bugs);
    }
    Ok(())
}

fn priority(method: &MethodContext, branch: usize, target: usize) -> i32 {
    let Some(table) = method.line_numbers() else { return LOW_PRIORITY };
    let branch_line = line_at(table, branch);
    let target_line = line_at(table, target);
    let later_lines = table.iter().map(|(_, line)| i32::from(*line)).filter(|l| *l > branch_line);
    let next_line = later_lines.min().unwrap_or(i32::MAX);
    if branch_line + 1 == target_line || branch_line == target_line && next_line == branch_line + 1
    {
        HIGH_PRIORITY
    } else if branch_line + 2 < target_line.max(next_line) {
        LOW_PRIORITY
    } else {
        NORMAL_PRIORITY
    }
}
