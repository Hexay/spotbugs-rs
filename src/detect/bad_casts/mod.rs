//! Port of `FindBadCast2`: casts and `instanceof` whose outcome is known, and doubtful casts.

mod doubtful;
mod judge;
mod operand;

use super::context::{is_synthetic, ClassContext};
use super::crashes::{thrown_in, uncaught};
use super::method_context::{line_at, MethodContext};
use super::type_switches::TypeSwitches;
use crate::analysis::MemberId;
use crate::bugs::{BugAccumulator, BugReporter, NORMAL_PRIORITY};
use crate::cfg::Operand;
use crate::classfile::instructions::op;
use crate::classfile::reader;
use crate::dataflow::Result;
use crate::types::Type;
use judge::{Cast, Judge};

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> reader::Result<()> {
    for method in class.methods_with_code() {
        if is_synthetic(method.method) || !method.has_opcode(&[op::CHECKCAST, op::INSTANCEOF]) {
            continue;
        }
        // TODO: log errors other than skipped methods.
        if let Some(found) = uncaught(search(&method, bugs))? {
            found.report_unshared(bugs);
        }
    }
    Ok(())
}

fn search(method: &MethodContext, bugs: &mut BugReporter) -> Result<BugAccumulator> {
    let analyses = method.analyses()?;
    let (types, nulls) = (analyses.types()?, analyses.null_values()?);
    let callers = [("analyzeMethod", 191), ("visitClassContext", 114)];
    let repeated = method.repeated_lines().map_err(|e| thrown_in(e, "FindBadCast2", &callers))?;
    let (cfg, code) = (&analyses.cfg, &analyses.cfg.code);
    let mut judge = Judge::new(method, &analyses);
    let mut switches = TypeSwitches::default();
    let mut was_generic_call = false;
    for at in cfg.locations() {
        let (instruction, pc) = (code.instruction(at.handle), code.position(at.handle));
        let follows_generic_call = std::mem::take(&mut was_generic_call);
        switches.see(instruction, pc);
        if let Some(called) = instruction.member().filter(|_| instruction.is_call()) {
            was_generic_call = is_generic(method, called);
        }
        let is_checked = match instruction.opcode {
            op::CHECKCAST => true,
            op::INSTANCEOF => false,
            _ => continue,
        };
        let Operand::Class { name, .. } = &instruction.operand else { continue };
        let line = method.line_numbers().map_or(-1, |table| line_at(table, pc as usize));
        let is_split =
            cfg.locations_of(at.handle).count() > 1 || line > 0 && repeated.contains(&line);
        let nulls = nulls.at(at)?.frame;
        if !nulls.is_valid() || is_split && !is_checked {
            continue;
        }
        let is_null = nulls.peek()?.is_null();
        let frame = types.at(at)?;
        if !frame.is_valid() {
            continue;
        }
        let operand = frame.peek()?;
        if matches!(operand.kind, Type::Top) {
            continue;
        }
        let target = Type::of_constant(name);
        if is_null || matches!(operand.kind, Type::Null) {
            if !is_checked {
                let mut bug = method.method_gen_bug("NP_NULL_INSTANCEOF", NORMAL_PRIORITY, cfg);
                bug.annotations.push(method.class.type_annotation(&target.descriptor()));
                judge.found.add(bug, method.source_line_of(cfg, at), bugs);
            }
            continue;
        }
        let is_same = operand.kind.java_equals(&target);
        if !operand.kind.is_reference()
            || !is_checked && types.analysis.is_implied_by_generics(&operand.kind)
            || is_checked && (is_same || switches.is_case_cast(pc))
        {
            continue;
        }
        let cast =
            Cast { at, operand, target, is_checked, is_same, is_split, follows_generic_call };
        if judge.see(&cast, bugs)?.is_break() {
            return Ok(BugAccumulator::default());
        }
    }
    Ok(judge.found)
}

/// Whether the return type of a method may depend on its arguments.
fn is_generic(method: &MethodContext, called: &MemberId) -> bool {
    let shared = method.class.shared;
    let called = shared.stack.members.method(&shared.classes, called.as_ref(), called.is_static);
    let class = shared.classes.get(&called.class).ok().filter(|_| called.is_resolved);
    let declared = class.as_ref().and_then(|class| called.find_in(&class.methods));
    declared.and_then(|method| method.source_signature()).is_some_and(|signature| {
        signature.starts_with('<')
            || signature.contains("java/lang/Class")
            || signature.contains(")T")
    })
}
