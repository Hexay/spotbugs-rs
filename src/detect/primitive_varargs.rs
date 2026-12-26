//! Port of `VarArgsProblems`: an array of primitives as the only element of `Object...`.

use super::context::ClassContext;
use super::method_context::MethodContext;
use crate::bugs::{
    BugAnnotation, BugReporter, TypeAnnotation, HIGH_PRIORITY, NORMAL_PRIORITY,
};
use crate::classfile::instructions::{op, Instruction, Instructions};
use crate::classfile::reader::Result;

const ALOAD_2: u8 = op::ALOAD_0 + 2;

/// Progress through `new int[][] { array }`, with the element type once that is known.
#[derive(Clone, Copy)]
enum Stage<'a> {
    Start,
    LengthLoaded,
    ArrayCreated(&'a str),
    Duplicated(&'a str),
    IndexLoaded(&'a str),
    ElementLoaded(&'a str),
    ElementStored(&'a str),
    /// After a jump over a single instruction, as in a conditional expression.
    Skipping,
}

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    let constants = &class.class.constants;
    for method in class.methods_with_code() {
        let mut stage = Stage::Start;
        for instruction in Instructions::new(&method.code.bytecode) {
            let instruction = instruction?;
            let target = instruction.branch_target();
            stage = match (stage, instruction.opcode) {
                (_, op::GOTO) if target == Some(instruction.pc as i64 + 4) => Stage::Skipping,
                (Stage::Start, op::ICONST_1) => Stage::LengthLoaded,
                (Stage::LengthLoaded, op::ANEWARRAY) => {
                    match constants.class_name(instruction.index())? {
                        element @ ("[I" | "[J" | "[D" | "[F" | "[S" | "[C" | "[B") => {
                            Stage::ArrayCreated(element)
                        }
                        _ => Stage::Start,
                    }
                }
                (Stage::ArrayCreated(element), op::DUP) => Stage::Duplicated(element),
                (Stage::Duplicated(element), op::ICONST_0) => Stage::IndexLoaded(element),
                // The original leaves out `aload_3`.
                (Stage::IndexLoaded(element), op::ALOAD | op::ALOAD_0..=ALOAD_2) => {
                    Stage::ElementLoaded(element)
                }
                (Stage::ElementLoaded(element), op::AASTORE) => Stage::ElementStored(element),
                (
                    Stage::ElementStored(element),
                    op::INVOKEVIRTUAL..=op::INVOKEINTERFACE,
                ) if !report(&method, element, &instruction, bugs)? => {
                    Stage::ElementStored(element)
                }
                _ => Stage::Start,
            };
        }
    }
    Ok(())
}

/// Returns whether the call has a last parameter of the right type.
fn report(
    method: &MethodContext,
    element: &str,
    call: &Instruction,
    bugs: &mut BugReporter,
) -> Result<bool> {
    let class = method.class;
    let called = class.class.constants.member(call.index())?;
    if !called.descriptor.contains("Ljava/lang/Object;)") {
        return Ok(false);
    }
    let is_as_list = called.name == "asList" && called.class == "java/util/Arrays";
    let priority = if is_as_list { HIGH_PRIORITY } else { NORMAL_PRIORITY };
    let mut bug = method.bug("VA_PRIMITIVE_ARRAY_PASSED_TO_OBJECT_VARARG", priority);
    let is_static = call.opcode == op::INVOKESTATIC;
    bug.annotations.extend([
        BugAnnotation::Type(TypeAnnotation {
            descriptor: element.to_owned(),
            role: TypeAnnotation::FOUND_ROLE,
            type_parameters: None,
            source_lines: None,
        }),
        BugAnnotation::Method(class.called_method(called, is_static)),
        BugAnnotation::SourceLine(method.source_line_at(call.pc)),
    ]);
    bugs.report(bug);
    Ok(true)
}
