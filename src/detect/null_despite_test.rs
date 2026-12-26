//! Port of `FindNullDerefsInvolvingNonShortCircuitEvaluation`: a null check joined by `&` or `|`
//! does not keep the value from being dereferenced.

use super::context::ClassContext;
use super::method_context::MethodContext;
use crate::bugs::{BugAnnotation, BugInstance, BugReporter, SourceLine, NORMAL_PRIORITY};
use crate::cfg::Location;
use crate::classfile::instructions::op;
use crate::classfile::reader;
use crate::dataflow::Result;
use crate::stack::{Item, SpecialKind};

/// A joined condition: which operator, and which jump depends on it.
struct Condition {
    pc: i32,
    operator: u8,
    jump: u8,
}

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> reader::Result<()> {
    for method in class.methods_with_code() {
        let mut scan = method.stack_scan();
        while let Some(at) = scan.next()? {
            let operator = at.opcode();
            let Some(jump @ (op::IFEQ | op::IFNE)) = method.opcode_after(&at.instruction) else {
                continue;
            };
            if !matches!(operator, op::IAND | op::IOR) {
                continue;
            }
            let condition = Condition { pc: at.pc(), operator, jump };
            for depth in [1, 0] {
                let item = scan.stack.item(depth).borrow().clone();
                if condition.is_decided_by_null(&item) {
                    // TODO: log the error.
                    let bug = check(&method, &condition, item.pc).unwrap_or(None);
                    bug.into_iter().for_each(|bug| bugs.report(bug));
                }
            }
        }
    }
    Ok(())
}

impl Condition {
    fn is_decided_by_null(&self, item: &Item) -> bool {
        matches!(
            (item.special_kind, self.operator),
            (SpecialKind::ZeroMeansNull, op::IAND) | (SpecialKind::NonzeroMeansNull, op::IOR)
        )
    }
}

/// `tested` is where the value of the null check was computed.
fn check(method: &MethodContext, condition: &Condition, tested: i32) -> Result<Option<BugInstance>> {
    let analyses = method.analyses()?;
    let (cfg, code) = (&analyses.cfg, &analyses.cfg.code);
    let find = |pc: i32| cfg.locations().find(|at| code.position(at.handle) == pc);
    let (Some(produced), Some(branch)) = (find(tested), find(condition.pc + 1)) else {
        return Ok(None);
    };
    let nulls = analyses.null_values()?;
    let numbers = analyses.value_numbers()?.at(produced)?;
    let dereferences = analyses.dereferences()?;
    let value = *numbers.frame.peek()?;
    if nulls.at(produced)?.frame.peek()?.is_non_null() {
        return Ok(None);
    }
    let jumps_if_null = (condition.operator == op::IAND) != (condition.jump == op::IFNE);
    let after_null = match jumps_if_null {
        true => code.instruction(branch.handle).target(),
        false => code.next(branch.handle),
    };
    let after_null = cfg.locations().find(|at| Some(at.handle) == after_null);
    let Some(after_null) = after_null else { return Ok(None) };
    let certain = dereferences.at(after_null)?;
    if !certain.contains(value) {
        return Ok(None);
    }

    let line = |at: Location, role| {
        BugAnnotation::SourceLine(SourceLine { role, ..method.source_line_of(cfg, at) })
    };
    let known_null = line(produced, "SOURCE_LINE_KNOWN_NULL");
    let dereferenced = certain.locations(value);
    let is_repeated = dereferenced.len() > 1;
    let mut lines: Vec<_> =
        dereferenced.into_iter().map(|at| line(at, "SOURCE_LINE_DEREF")).collect();
    lines.insert(if is_repeated { 0 } else { lines.len() }, known_null);
    let kind = if is_repeated { "NP_GUARANTEED_DEREF" } else { "NP_NULL_ON_SOME_PATH" };
    let mut bug = method.bug(kind, NORMAL_PRIORITY);
    bug.annotations.extend(method.annotation_of_value(cfg, produced, value, &numbers));
    bug.annotations.extend(lines);
    Ok(Some(bug))
}
