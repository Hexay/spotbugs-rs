//! Port of `FindSelfComparison`: comparing a value with itself, and assigning a field twice.

use std::rc::Rc;

use super::context::{ClassContext, ACC_FINAL, ACC_STATIC, ACC_SYNTHETIC, ACC_VOLATILE};
use super::crashes::thrown_at_opcode;
use super::edit_distance::edit_distance_ratio;
use super::method_context::{line_at, MethodContext};
use crate::analysis::MemberId;
use crate::bugs::{
    BugAccumulator, BugAnnotation, BugInstance, BugReporter, FieldAnnotation, HIGH_PRIORITY,
    NORMAL_PRIORITY,
};
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::classfile::Member;
use crate::stack::{argument_count, At, Item, ItemRef, OpcodeStack};

/// The last assignment to a field, if nothing important happened since.
struct Assignment {
    pc: usize,
    field: Rc<MemberId>,
    object: ItemRef,
    value: ItemRef,
}

/// `found` outlives a class whose visit crashes.
pub fn visit(
    found: &mut BugAccumulator,
    class: &ClassContext,
    bugs: &mut BugReporter,
) -> Result<()> {
    for method in class.methods_with_code() {
        let mut assignment = None;
        let mut last_call = -1;
        let mut scan = method.stack_scan();
        while let Some(at) = scan.next_instruction()? {
            if !scan.stack.is_top() {
                let mut bug = None;
                if scan.stack.is_jump_target(at.pc()) {
                    assignment = None;
                }
                if at.opcode() == op::PUTFIELD {
                    let next = assign(&at, &scan.stack);
                    if let (Some(last), Some(next)) = (&assignment, &next) {
                        bug = check_assignments(&method, &at, last, next)?;
                    }
                    assignment = next;
                } else if matches!(at.opcode(), op::IRETURN..=op::RETURN)
                    || at.opcode() == op::GETFIELD
                        && assignment.as_ref().is_some_and(|last| reads(&at, last, &scan.stack))
                {
                    assignment = None;
                }
                if let Some(kind) = comparison_kind(&method, &at)? {
                    bug = check_operands(&method, &at, &scan.stack, kind, last_call)?;
                }
                if let Some(bug) = bug {
                    found.add(bug, method.accumulated_line_at(at.instruction.pc), bugs);
                }
                if matches!(at.opcode(), op::INVOKEVIRTUAL..=op::INVOKEINTERFACE) {
                    last_call = at.pc();
                }
            }
            if at.instruction.is_branch() {
                assignment = None;
            }
        }
        std::mem::take(found).report(bugs);
    }
    Ok(())
}

fn assign(at: &At, stack: &OpcodeStack) -> Option<Assignment> {
    let field = at.found_field().ok()??.id;
    Some(Assignment { pc: at.instruction.pc, field, object: stack.item(1), value: stack.item(0) })
}

fn reads(at: &At, last: &Assignment, stack: &OpcodeStack) -> bool {
    at.found_field().ok().flatten().is_some_and(|field| field.id == last.field)
        && stack.item(0).borrow().is_same_value(&last.object.borrow())
}

fn check_assignments(
    method: &MethodContext,
    at: &At,
    last: &Assignment,
    next: &Assignment,
) -> Result<Option<BugInstance>> {
    let access = access_of(method.class, &next.field);
    let reference = method.class.class.constants.member(at.instruction.index())?;
    if last.pc + 10 <= next.pc
        || next.field != last.field
        || access & ACC_SYNTHETIC != 0
        || !next.object.borrow().is_same_value(&last.object.borrow())
    {
        return Ok(None);
    }
    let Ok(class) = method.class.shared.classes.get(reference.class) else { return Ok(None) };
    let is_adjacent = match method.line_numbers() {
        Some(table) => {
            let (first, second) = (line_at(table, last.pc), line_at(table, next.pc));
            first == second || first + 1 == second
        }
        None => last.pc + 3 == next.pc,
    };
    if !is_adjacent {
        return Ok(None);
    }
    let is_repeated = *next.value.borrow() == *last.value.borrow() && last.pc + 3 != next.pc;
    let is_default = last.value.borrow().is_null || last.value.borrow().has_int_constant(0);
    let intended = intended_field(&next.field, &class.name, &class.fields, is_default);
    let priority = NORMAL_PRIORITY
        + i32::from(is_repeated)
        + i32::from(is_default)
        + i32::from(access & ACC_VOLATILE != 0)
        - i32::from(intended.is_some());
    let mut bug = method.bug("SA_FIELD_DOUBLE_ASSIGNMENT", priority);
    let field = method.class.referenced_field(reference, false);
    bug.annotations.push(BugAnnotation::Field(field));
    if let Some(intended) = intended {
        let field = method.class.referenced_field(intended.as_ref(), false);
        let role = FieldAnnotation::DID_YOU_MEAN_ROLE;
        bug.annotations.push(BugAnnotation::Field(FieldAnnotation { role, ..field }));
    }
    Ok(Some(bug))
}

/// The field with the most similar name that could have been meant.
fn intended_field(
    field: &MemberId,
    class: &str,
    fields: &[Member],
    is_default: bool,
) -> Option<MemberId> {
    let candidates: Vec<&Member> = fields
        .iter()
        .filter(|f| {
            (field.class != class || f.name != field.name)
                && f.access & (ACC_STATIC | ACC_FINAL | ACC_SYNTHETIC) == 0
                && f.descriptor == field.descriptor
        })
        .collect();
    let mut best: Option<(f64, &Member)> = None;
    for candidate in &candidates {
        let distance = edit_distance_ratio(&field.name, &candidate.name);
        if distance < best.map_or(2.0, |(distance, _)| distance) {
            best = Some((distance, candidate));
        }
    }
    let (distance, best) = best?;
    let is_plausible = distance <= 0.6 || candidates.len() == 1 && !is_default;
    is_plausible.then(|| MemberId {
        class: class.to_owned(),
        name: best.name.clone(),
        ..field.clone()
    })
}

/// How an instruction combines two values that should not be the same.
fn comparison_kind(method: &MethodContext, at: &At) -> Result<Option<&'static str>> {
    Ok(match at.opcode() {
        op::INVOKEVIRTUAL | op::INVOKEINTERFACE if compares_objects(method, at)? => {
            Some("COMPARISON")
        }
        op::LOR | op::LAND | op::LXOR | op::LSUB | op::IOR | op::IAND | op::IXOR | op::ISUB => {
            Some("COMPUTATION")
        }
        op::LCMP | op::IF_ICMPEQ..=op::IF_ACMPNE => Some("COMPARISON"),
        _ => None,
    })
}

fn compares_objects(method: &MethodContext, at: &At) -> Result<bool> {
    let class = method.class.class;
    let is_test = |name: &str| name.to_lowercase().contains("test");
    let superclass = class.superclass.as_deref().unwrap_or_default();
    if [&class.name, &method.method.name, superclass].into_iter().any(is_test)
        || method.code.bytecode.get(at.instruction.next_pc()) == Some(&op::POP)
    {
        return Ok(false);
    }
    let called = class.constants.member(at.instruction.index())?;
    let returned = match called.name {
        "equals" | "endsWith" | "startsWith" | "contains" | "equalsIgnoreCase" => ";)Z",
        "compareTo" | "compareToIgnoreCase" => ";)I",
        _ => return Ok(false),
    };
    Ok(called.descriptor.ends_with(returned) && argument_count(called.descriptor) == 1)
}

fn check_operands(
    method: &MethodContext,
    at: &At,
    stack: &OpcodeStack,
    kind: &str,
    last_call: i32,
) -> Result<Option<BugInstance>> {
    let (first, second) = (stack.item(0), stack.item(1));
    let (first, second) = (&*first.borrow(), &*second.borrow());
    let is_float = |item: &Item| matches!(&*item.signature, "D" | "F");
    if is_float(first) || is_float(second) {
        return Ok(None);
    }
    let repeated = method.repeated_lines().map_err(|e| {
        let line = match (at.instruction.is_call(), kind) {
            (true, _) => 205,
            (false, "COMPUTATION") => 218,
            (false, _) => 229,
        };
        let callers = [("checkForSelfOperation", 274), ("sawOpcode", line)];
        thrown_at_opcode(e, "FindSelfComparison", &callers, Some(72))
    })?;
    let Some(distance) = distance_in_lines(method, first.pc, second.pc, last_call) else {
        return Ok(None);
    };
    let is_same_object = |field: &MemberId| {
        let register = first.field_loaded_from_register;
        field.is_static || register != -1 && register == second.field_loaded_from_register
    };
    let same_field = first.field().filter(|f| second.field() == Some(*f) && is_same_object(f));
    if let Some(field) = same_field {
        let line = method.source_line_at(at.instruction.pc).lines.0;
        if distance > 1 && line > 0 && repeated.contains(&line) {
            return Ok(None);
        }
        let is_volatile = access_of(method.class, field) & ACC_VOLATILE != 0;
        let priority = NORMAL_PRIORITY + i32::from(is_volatile) + i32::from(distance > 1);
        let mut bug = method.bug(&format!("SA_FIELD_SELF_{kind}"), priority);
        bug.annotations.push(method.class.known_field(field));
        if matches!(at.opcode(), op::INVOKEVIRTUAL..=op::INVOKEINTERFACE) {
            bug.annotations.push(method.called_method(at, stack)?);
        }
        return Ok(Some(bug));
    }
    if !first.is_same_value(second) || first.register < 0 {
        return Ok(None);
    }
    let priority = if distance > 1 { NORMAL_PRIORITY } else { HIGH_PRIORITY };
    let mut bug = method.bug(&format!("SA_LOCAL_SELF_{kind}"), priority);
    let variable = method.local_variable(first.register, at.pc(), first.pc);
    bug.annotations.push(BugAnnotation::LocalVariable(variable));
    Ok(Some(bug))
}

/// How far apart two values were loaded, estimated if there are no line numbers. `None` if a call
/// may have changed the value in between.
fn distance_in_lines(
    method: &MethodContext,
    first: i32,
    second: i32,
    last_call: i32,
) -> Option<i32> {
    if first == -1 || second == -1 {
        return Some(0);
    }
    let is_before_call = first.min(second) < last_call;
    match method.line_numbers() {
        Some(table) => {
            let line = |pc: i32| line_at(table, pc as usize);
            let distance = (line(first) - line(second)).abs();
            (!is_before_call || distance == 0).then_some(distance)
        }
        None => {
            let distance = (first - second).abs();
            (!is_before_call || distance <= 4).then_some(distance / 10)
        }
    }
}

fn access_of(class: &ClassContext, field: &MemberId) -> u16 {
    let declaring = class.shared.classes.get(&field.class).ok().filter(|_| field.is_resolved);
    let declared = declaring.and_then(|class| Some(field.find_in(&class.fields)?.access));
    declared.unwrap_or(0)
}
