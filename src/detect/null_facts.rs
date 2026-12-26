//! Ports of `NoteNonnullReturnValues` and `NoteUnconditionalParamDerefs`, which fill the tables that
//! the null pointer analysis uses for calls.

use super::context::{ClassContext, ACC_FINAL, ACC_PRIVATE, ACC_STATIC};
use super::method_context::MethodContext;
use super::try_blocks::CATCH_NULL;
use crate::analysis::methods_in_call_order;
use crate::bugs::{
    BugAnnotation, BugInstance, BugReporter, LocalVariableAnnotation, NORMAL_PRIORITY,
};
use crate::cfg::ENTRY;
use crate::classfile::descriptor::{argument_types, return_type, size_of};
use crate::classfile::instructions::op;
use crate::classfile::{reader, ExceptionHandler, Member};
use crate::dataflow::{method_of, Result};
use crate::nullness::{Element, When};

fn methods<'c>(
    class: &'c ClassContext<'c>,
    is_wanted: impl Fn(&Member) -> bool,
) -> reader::Result<Vec<MethodContext<'c>>> {
    let shared = class.shared;
    let is_app_class = shared.classes.is_app_class(&class.class.name);
    if !is_app_class && !shared.effort.includes_referenced_classes() {
        return Ok(Vec::new());
    }
    let methods = methods_in_call_order(class.class)?.into_iter();
    let wanted = methods.filter(|method| is_wanted(method));
    Ok(wanted.filter_map(|m| Some(MethodContext { class, method: m, code: m.code()? })).collect())
}

fn is_reference(descriptor: &str) -> bool {
    descriptor.starts_with(['L', '['])
}

pub fn note_nonnull_returns(class: &ClassContext, _: &mut BugReporter) -> reader::Result<()> {
    for method in methods(class, |method| is_reference(return_type(&method.descriptor)))? {
        // TODO: log errors other than skipped methods.
        let _ = note_nonnull_return(&method);
    }
    Ok(())
}

fn note_nonnull_return(method: &MethodContext) -> Result<()> {
    let analyses = method.analyses()?;
    let nulls = analyses.null_values()?;
    let code = &analyses.cfg.code;
    for at in analyses.cfg.locations() {
        if code.instruction(at.handle).opcode == op::ARETURN {
            let frame = nulls.at(at)?.frame;
            if frame.is_valid() && !frame.peek()?.is_non_null() {
                return Ok(());
            }
        }
    }
    let knowledge = analyses.knowledge();
    let id = method_of(code, knowledge);
    knowledge.nullness.nonnull_returns.borrow_mut().insert((*id).clone(), true);
    Ok(())
}

pub fn note_dereferences(class: &ClassContext, bugs: &mut BugReporter) -> reader::Result<()> {
    find_dereferences(class)?.into_iter().for_each(|bug| bugs.report(bug));
    Ok(())
}

/// `BuildUnconditionalParamDerefDatabase`. Returns the bugs that not every subclass reports.
pub fn find_dereferences(class: &ClassContext) -> reader::Result<Vec<BugInstance>> {
    let mut bugs = Vec::new();
    for method in methods(class, |method| argument_types(&method.descriptor).any(is_reference))? {
        // TODO: log errors other than skipped methods.
        let _ = note_dereferenced(&method, &mut bugs);
    }
    Ok(bugs)
}

fn note_dereferenced(method: &MethodContext, bugs: &mut Vec<BugInstance>) -> Result<()> {
    let analyses = method.analyses()?;
    let numbers = &analyses.value_numbers()?.analysis;
    let certain = analyses.dereferences()?.result(ENTRY);
    let knowledge = analyses.knowledge();
    let nullness = knowledge.nullness();
    let id = method_of(&analyses.cfg.code, knowledge);
    let Member { access, name, descriptor, .. } = method.method;
    let is_static = access & ACC_STATIC != 0;
    let is_equals = name == "equals" && descriptor == "(Ljava/lang/Object;)Z" && !is_static;
    let mut parameters = 0u32;
    let mut slot = usize::from(!is_static);
    for (index, kind) in argument_types(descriptor).enumerate() {
        let value = numbers.entry_value(slot);
        slot += size_of(kind);
        if !certain.contains(value) {
            continue;
        }
        let element = Element::Parameter((*id).clone(), index);
        let is_annotated = nullness.direct_annotation(&element).is_some();
        let is_implicit = is_equals && !is_annotated;
        if is_implicit && method.code.handlers.iter().any(|h| catches_everything(method, h)) {
            return Ok(());
        }
        let when = if is_implicit { Some(When::Maybe) } else { nullness.effective(&element) };
        let position = |at: &crate::cfg::Location| analyses.cfg.code.position(at.handle);
        let is_caught = || certain.locations(value).iter().all(|at| method.catches_null(position(at)));
        let is_noted = when == Some(When::Always) || !is_caught() && when.is_none();
        if is_noted {
            parameters |= u32::from(index < 32) << (index % 32);
        } else if let Some(when) = when.filter(|_| !is_caught()) {
            let is_fixed = access & (ACC_STATIC | ACC_FINAL | ACC_PRIVATE) != 0
                || name == "<init>"
                || method.class.class.access & ACC_FINAL != 0;
            let priority = NORMAL_PRIORITY - i32::from(when != When::Unknown)
                - i32::from(is_fixed)
                + i32::from(!is_annotated);
            let kind = if is_implicit {
                "NP_EQUALS_SHOULD_HANDLE_NULL_ARGUMENT"
            } else {
                "NP_PARAMETER_MUST_BE_NONNULL_BUT_MARKED_AS_NULLABLE"
            };
            let mut bug = method.plain_bug(kind, priority);
            // The original takes the index of the parameter for that of the variable.
            let local = (index + usize::from(!is_static)) as i32;
            bug.annotations.push(parameter_variable(method, local));
            bugs.push(bug);
        }
    }
    if parameters != 0 {
        knowledge.nullness.dereferenced.borrow_mut().insert((*id).clone(), parameters);
    }
    Ok(())
}

/// `LocalVariableAnnotation.getParameterLocalVariableAnnotation`
pub fn parameter_variable(method: &MethodContext, local: i32) -> BugAnnotation {
    let variable = method.local_variable(local, 0, 0);
    let role = if variable.role == LocalVariableAnnotation::NAMED_ROLE {
        LocalVariableAnnotation::PARAMETER_NAMED_ROLE
    } else {
        LocalVariableAnnotation::PARAMETER_ROLE
    };
    BugAnnotation::LocalVariable(LocalVariableAnnotation { role, ..variable })
}

/// Whether the whole of `equals` is in a try block, after which it returns false.
fn catches_everything(method: &MethodContext, handler: &ExceptionHandler) -> bool {
    let code = &method.code.bytecode;
    let start = usize::from(handler.handler_pc);
    let caught = method.class.class.constants.class_name(handler.catch_type);
    handler.start_pc == 0
        && handler.end_pc + 1 == handler.handler_pc
        && start + 3 == code.len()
        && code[start + 1..] == [op::ICONST_0, op::IRETURN]
        && caught.is_ok_and(|class| CATCH_NULL.contains(&class))
}
