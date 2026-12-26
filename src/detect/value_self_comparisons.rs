//! Port of `FindSelfComparison2`: comparing a local variable with itself, found by value numbers.

use std::collections::HashSet;

use super::context::ClassContext;
use super::crashes::{thrown_in, uncaught};
use super::method_context::MethodContext;
use crate::bugs::{BugAnnotation, BugReporter, HIGH_PRIORITY, NORMAL_PRIORITY};
use crate::cfg::{Cfg, Instruction, Location};
use crate::classfile::descriptor::argument_count;
use crate::classfile::instructions::op;
use crate::classfile::reader;
use crate::dataflow::{Result, ValueFrame, ValueNumber};

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> reader::Result<()> {
    for method in class.methods_with_code() {
        // TODO: log errors other than skipped methods.
        uncaught(analyze(&method, bugs))?;
    }
    Ok(())
}

fn analyze(method: &MethodContext, bugs: &mut BugReporter) -> Result<()> {
    let analyses = method.analyses()?;
    let cfg = &analyses.cfg;
    let numbers = analyses.value_numbers()?;
    let is_test = is_test(method);
    let mut repeated_lines: Option<HashSet<i32>> = None;
    for at in cfg.locations() {
        let instruction = cfg.code.instruction(at.handle);
        let kind = match instruction.opcode {
            op::INVOKEVIRTUAL | op::INVOKEINTERFACE
                if !is_test && is_comparison(instruction) && !is_ignored(cfg, at) =>
            {
                "SA_LOCAL_SELF_COMPARISON"
            }
            op::LCMP | op::IF_ICMPEQ..=op::IF_ACMPNE => "SA_LOCAL_SELF_COMPARISON",
            op::LOR | op::LAND | op::LXOR | op::LSUB | op::IOR | op::IAND | op::IXOR => {
                "SA_LOCAL_SELF_COMPUTATION"
            }
            // `FindSelfComparison` reports `isub`.
            _ => continue,
        };
        let Some(annotation) = variable_on_both_sides(method, cfg, at, &numbers.at(at)?)? else {
            continue;
        };
        let line = method.source_line_of(cfg, at);
        if repeated_lines.is_none() {
            let caller = match (instruction.is_call(), kind) {
                (true, _) => 130,
                (false, "SA_LOCAL_SELF_COMPUTATION") => 145,
                (false, _) => 156,
            };
            let callers =
                [("checkForSelfOperation", 220), ("analyzeMethod", caller), ("visitClassContext", 74)];
            let found = method.repeated_lines();
            repeated_lines = Some(found.map_err(|e| thrown_in(e, "FindSelfComparison2", &callers))?);
        }
        if line.lines.0 > 0 && repeated_lines.iter().any(|lines| lines.contains(&line.lines.0)) {
            continue;
        }
        let is_normal = instruction.opcode == op::LSUB || instruction.is_call();
        let priority = if is_normal { NORMAL_PRIORITY } else { HIGH_PRIORITY };
        let mut bug = method.method_gen_bug(kind, priority, cfg);
        if let Some(called) = instruction.reference() {
            let called = method.class.called_method(called, false);
            bug.annotations.push(BugAnnotation::Method(called));
        }
        bug.annotations.extend([annotation, BugAnnotation::SourceLine(line)]);
        bugs.report(bug);
    }
    Ok(())
}

fn is_test(method: &MethodContext) -> bool {
    let class = method.class.class;
    let superclass = class.superclass.as_deref().unwrap_or("java/lang/Object");
    [&*method.method.name, &*class.name, superclass]
        .iter()
        .any(|name| name.to_lowercase().contains("test"))
}

fn is_comparison(call: &Instruction) -> bool {
    let Some(called) = call.reference() else { return false };
    let result = match called.name {
        "equals" | "endsWith" | "startsWith" | "contains" | "equalsIgnoreCase" => ";)Z",
        "compareTo" | "compareToIgnoreCase" => ";)I",
        _ => return false,
    };
    called.descriptor.ends_with(result) && argument_count(called.descriptor) == 1
}

/// Whether the result of a call is dropped.
fn is_ignored(cfg: &Cfg, call: Location) -> bool {
    let next = cfg.code.next(call.handle);
    next.is_some_and(|next| cfg.code.instruction(next).opcode == op::POP)
}

fn variable_on_both_sides(
    method: &MethodContext,
    cfg: &Cfg,
    at: Location,
    fact: &ValueFrame,
) -> Result<Option<BugAnnotation>> {
    let frame = &fact.frame;
    if !frame.is_valid() {
        return Ok(None);
    }
    let opcode = cfg.code.instruction(at.handle).opcode;
    let is_wide = matches!(opcode, op::LCMP | op::LXOR | op::LAND | op::LOR | op::LSUB);
    let value = *frame.stack_value(0)?;
    if *frame.stack_value(if is_wide { 2 } else { 1 })? != value
        || value.has_flag(ValueNumber::CLASS_OBJECT)
        || value.has_flag(ValueNumber::CONSTANT_VALUE)
        || fact.loads.source(value).is_some()
    {
        return Ok(None);
    }
    let local = method.local_with_value(cfg, at, value, frame);
    Ok(local.map(BugAnnotation::LocalVariable))
}
