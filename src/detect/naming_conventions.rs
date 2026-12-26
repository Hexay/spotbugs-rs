//! Port of `TestASM`.

use super::context::{ClassContext, ACC_FINAL, ACC_PUBLIC, ACC_STATIC};
use super::method_context::MethodContext;
use crate::bugs::{BugAnnotation, BugReporter, LOW_PRIORITY, NORMAL_PRIORITY};
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::classfile::MemberRef;

const CEIL: MemberRef = MemberRef { class: "java/lang/Math", name: "ceil", descriptor: "(D)D" };

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    const CONSTANT: u16 = ACC_PUBLIC | ACC_STATIC | ACC_FINAL;
    for field in &class.class.fields {
        if field.access & CONSTANT == CONSTANT && field.name != field.name.to_uppercase() {
            let mut bug = class.bug("NM_FIELD_NAMING_CONVENTION", LOW_PRIORITY);
            bug.annotations.push(BugAnnotation::Field(class.field_annotation(field)));
            bugs.report(bug);
        }
    }
    for method in &class.class.methods {
        if method.name.starts_with(char::is_uppercase) {
            let kind = "NM_METHOD_NAMING_CONVENTION";
            bugs.report(class.bug_in_method(kind, NORMAL_PRIORITY, method));
        }
        if let Some(code) = method.code() {
            find_ceil_of_int(&MethodContext { class, method, code }, bugs)?;
        }
    }
    Ok(())
}

fn find_ceil_of_int(method: &MethodContext, bugs: &mut BugReporter) -> Result<()> {
    if !has_labels(method)? {
        return Ok(());
    }
    let mut previous = op::NOP;
    for instruction in method.instructions() {
        let instruction = instruction?;
        if previous == op::I2D
            && instruction.is_static_call()
            && method.member(&instruction)? == CEIL
        {
            let kind = "ICAST_INT_CAST_TO_DOUBLE_PASSED_TO_CEIL";
            bugs.report(method.class.bug_in_method(kind, NORMAL_PRIORITY, method.method));
        }
        previous = instruction.opcode;
    }
    Ok(())
}

/// Without any label the original does not know where instructions are, and finds nothing.
fn has_labels(method: &MethodContext) -> Result<bool> {
    let code = method.code;
    if !code.handlers.is_empty()
        || method.line_numbers().is_some_and(|lines| !lines.is_empty())
        || code.local_variables().is_some_and(|variables| !variables.is_empty())
    {
        return Ok(true);
    }
    for instruction in method.instructions() {
        if instruction?.is_branch() {
            return Ok(true);
        }
    }
    Ok(false)
}
