//! Port of `DroppedException`: catch blocks that do nothing.

use super::context::ClassContext;
use super::method_context::{line_at, MethodContext};
use crate::bugs::{
    BugAccumulator, BugAnnotation, BugReporter, ClassAnnotation, SourceLine, HIGH_PRIORITY,
    LOW_PRIORITY, NORMAL_PRIORITY,
};
use crate::classfile::instructions::{op, operand_count};
use crate::classfile::reader::Result;
use crate::classfile::ExceptionHandler;

const GOTO_LENGTH: usize = 3;

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    let mut found = BugAccumulator::default();
    for method in class.methods_with_code() {
        for handler in &method.code.handlers {
            let handler_pc = usize::from(handler.handler_pc);
            if handler_pc < 5 || leaves_try_block(&method.code.bytecode, handler) {
                continue;
            }
            let Some(exception) = caught_exception(class, handler)? else { continue };
            let Some(end) = end_of_empty_handler(&method.code.bytecode, handler_pc) else {
                continue;
            };
            let length = i32::from(handler.end_pc) - i32::from(handler.start_pc);
            if length < 4
                || matches!(
                    &*exception,
                    "java/lang/InterruptedException" | "java/lang/CloneNotSupportedException"
                )
                || is_named_as_ignored(&method, handler_pc)
            {
                continue;
            }
            let priority = priority(&method, handler_pc, end, length, &exception);
            if priority > LOW_PRIORITY {
                // The original does not look at the other handlers of the method either.
                break;
            }
            let mut bug = method.bug("DE_MIGHT_IGNORE", priority.max(HIGH_PRIORITY));
            let role = ClassAnnotation::EXCEPTION_ROLE;
            let caught = ClassAnnotation { role, ..class.foreign_class(&exception) };
            bug.annotations.push(BugAnnotation::Class(caught));
            method.add_line(handler_pc, &mut bug);
            let line = SourceLine { is_repeated: true, ..method.source_line_at(handler_pc) };
            found.add(bug, line, bugs);
        }
    }
    found.report(bugs);
    Ok(())
}

/// Whether there is a jump or return in the block. A switch counts as well, and a `goto` unless it
/// is the last instruction.
fn leaves_try_block(code: &[u8], handler: &ExceptionHandler) -> bool {
    let (mut pc, end) = (usize::from(handler.start_pc), usize::from(handler.end_pc));
    while pc <= end && pc < code.len() {
        let opcode = code[pc];
        let Some(operands) = operand_count(opcode) else { return true };
        pc += 1 + operands;
        match opcode {
            op::IRETURN..=op::RETURN | op::IFEQ..=op::IF_ACMPNE => return true,
            op::GOTO if pc < end => return true,
            _ => {}
        }
    }
    false
}

/// Slashed; `None` for unchecked exceptions.
fn caught_exception(class: &ClassContext, handler: &ExceptionHandler) -> Result<Option<String>> {
    if handler.catch_type == 0 {
        return Ok(Some("java/lang/Throwable".to_owned()));
    }
    let name = class.class.constants.class_name(handler.catch_type)?;
    let is_a = |supertype| class.shared.classes.is_known_subtype(name, supertype);
    let is_checked =
        is_a("java/lang/Exception") == Ok(true) && is_a("java/lang/RuntimeException") == Ok(false);
    Ok(is_checked.then(|| name.to_owned()))
}

/// Where the code continues if a handler only stores the exception and then returns or meets the
/// code after the `try` block.
fn end_of_empty_handler(code: &[u8], handler_pc: usize) -> Option<usize> {
    let store_length = match code[handler_pc] {
        op::ASTORE_0..=op::ASTORE_3 => 1,
        op::ASTORE => 2,
        _ => return None,
    };
    let after_store = handler_pc + store_length;
    let mut end = (code.get(after_store) == Some(&op::RETURN)).then_some(after_store);
    let offset_at = |pc: usize| {
        let bytes = code.get(pc..pc + 2)?;
        Some(usize::from(u16::from_be_bytes([bytes[0], bytes[1]])))
    };
    if handler_pc + 3 < code.len() && code[handler_pc - GOTO_LENGTH] == op::GOTO {
        let offset_before = offset_at(handler_pc - 2)?;
        if offset_before == GOTO_LENGTH + store_length {
            end = Some(after_store);
        }
        if code[after_store] == op::GOTO {
            let offset = offset_at(after_store + 1)?;
            if offset > 0 && offset + GOTO_LENGTH + store_length == offset_before {
                end = Some(after_store + GOTO_LENGTH);
            }
        }
    }
    end
}

fn is_named_as_ignored(method: &MethodContext, handler_pc: usize) -> bool {
    let code = &method.code.bytecode;
    let register = match code[handler_pc] {
        op::ASTORE => code[handler_pc + 1],
        short => short - op::ASTORE_0,
    };
    let pc = handler_pc as i32;
    let name = method.local_variable(register.into(), pc + 2, pc + 1).name;
    name.starts_with("ignore") || name.starts_with("cant")
}

fn priority(
    method: &MethodContext,
    handler_pc: usize,
    end: usize,
    length: i32,
    exception: &str,
) -> i32 {
    let has_unclear_lines = method.line_numbers().map_or(true, |lines| {
        next_executable_line(lines, end) - 1 > line_at(lines, handler_pc)
    });
    let is_broad = matches!(
        exception,
        "java/lang/Error"
            | "java/lang/Exception"
            | "java/lang/Throwable"
            | "java/lang/RuntimeException"
    );
    NORMAL_PRIORITY + i32::from(length == 4) + 2 * i32::from(has_unclear_lines)
        - i32::from(is_broad)
        - i32::from(is_broad && length > 30)
}

/// Port of `getNextExecutableLineNumber`.
fn next_executable_line(lines: &[(u16, u16)], pc: usize) -> i32 {
    let before = lines.iter().take_while(|(start, _)| usize::from(*start) < pc).count();
    let (before, after) = lines.split_at(before);
    let last_before = before.iter().map(|(_, line)| *line).max().unwrap_or(0);
    let next = after.iter().find(|(_, line)| *line > last_before);
    next.or(after.first()).or(before.last()).map_or(0, |(_, line)| i32::from(*line))
}
