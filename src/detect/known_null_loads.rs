//! Port of `LoadOfKnownNullValue`: loads of variables that are always null there. The original looks
//! for `finally` blocks that close such a variable, but its condition for them is never true.

use std::collections::HashSet;

use super::context::ClassContext;
use super::crashes::{thrown_in, uncaught};
use super::method_context::{line_at, MethodContext};
use crate::bugs::{BugAccumulator, BugAnnotation, BugReporter, NORMAL_PRIORITY};
use crate::cfg::{Handle, Location, Operand};
use crate::classfile::instructions::op;
use crate::classfile::reader;
use crate::dataflow::{MethodAnalyses, NullValue, Result, ValueNumber};

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> reader::Result<()> {
    for method in class.methods_with_code() {
        let mut found = BugAccumulator::default();
        // TODO: log errors other than skipped methods.
        uncaught(search(&method, &mut found, bugs))?;
        found.report(bugs);
    }
    Ok(())
}

struct Load {
    at: Location,
    value: NullValue,
}

fn search(
    method: &MethodContext,
    found: &mut BugAccumulator,
    bugs: &mut BugReporter,
) -> Result<()> {
    let callers = [("analyzeMethod", 77), ("visitClassContext", 62)];
    let repeated =
        method.repeated_lines().map_err(|e| thrown_in(e, "LoadOfKnownNullValue", &callers))?;
    let analyses = method.analyses()?;
    let (cfg, code) = (&analyses.cfg, &analyses.cfg.code);
    let loads = loads(&analyses)?;
    let useful: Vec<&Load> = loads.iter().filter(|load| !load.value.is_null()).collect();
    let useful_handles: HashSet<Handle> = useful.iter().map(|load| load.at.handle).collect();
    let line_of = |at: Location| {
        let pc = code.position(at.handle) as usize;
        method.line_numbers().map_or(-1, |table| line_at(table, pc))
    };
    let useful_lines: HashSet<i32> = useful.iter().map(|load| line_of(load.at)).collect();

    for Load { at, value } in loads {
        let Some(next) = code.next(at.handle).filter(|_| !useful_handles.contains(&at.handle))
        else {
            continue;
        };
        let next = code.instruction(next);
        let returns = |handle: Handle| code.instruction(handle).opcode == op::ARETURN;
        let is_returned = next.opcode == op::ARETURN
            || matches!(next.operand, Operand::Jump(to) if next.opcode == op::GOTO && returns(to));
        let line = line_of(at);
        let is_copied = line > 0 && repeated.contains(&line) && useful_lines.contains(&line);
        let previous = code.previous(at.handle);
        let previous_line = previous.map_or(-1, |handle| line_of(Location { handle, ..at }));
        let pc = code.position(at.handle);
        if is_returned
            || is_copied
            || line < previous_line
            || method.is_generated_for_resources(pc).unwrap_or(false)
        {
            continue;
        }
        let mut priority = NORMAL_PRIORITY + i32::from(!value.is_checked());
        let mut variable = None;
        if let Ok(numbers) = analyses.value_numbers().and_then(|numbers| numbers.after(at)) {
            if let Some(number) = numbers.frame.peek().ok().copied() {
                if number.has_flag(ValueNumber::CLASS_OBJECT) {
                    return Ok(());
                }
                variable = method.annotation_of_value(cfg, at, number, &numbers);
            }
        }
        if matches!(&variable, Some(v @ BugAnnotation::LocalVariable(_)) if !v.is_significant()) {
            priority += 1;
        }
        let mut bug = method.method_gen_bug("NP_LOAD_OF_KNOWN_NULL_VALUE", priority, cfg);
        bug.annotations.extend(variable);
        found.add(bug, method.source_line_of(cfg, at), bugs);
    }
    Ok(())
}

/// Reachable loads of local variables.
fn loads(analyses: &MethodAnalyses) -> Result<Vec<Load>> {
    let nulls = analyses.null_values()?;
    let code = &analyses.cfg.code;
    let mut loads = Vec::new();
    for at in analyses.cfg.locations() {
        let instruction = code.instruction(at.handle);
        let is_load = matches!(instruction.opcode, op::ALOAD | op::ALOAD_0..=op::ALOAD_3);
        let Some(local) = instruction.local().filter(|_| is_load) else { continue };
        let frame = nulls.at(at)?.frame;
        if frame.is_valid() {
            loads.push(Load { at, value: *frame.get(local.into()) });
        }
    }
    Ok(loads)
}
