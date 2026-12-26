//! Port of `IteratorIdioms`: `next` without a `NoSuchElementException`.

use super::context::{ClassContext, ACC_PUBLIC};
use super::method_context::MethodContext;
use crate::bugs::{BugAccumulator, BugReporter, LOW_PRIORITY, NORMAL_PRIORITY};
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;

#[derive(Default)]
struct Outline {
    handles_end: bool,
    has_call: bool,
    always_returns_true: bool,
    last_pc: usize,
}

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    if !class.shared.classes.is_subtype(&class.class.name, "java/util/Iterator") {
        return Ok(());
    }
    let mut found = BugAccumulator::default();
    let mut is_endless = false;
    for method in class.methods_with_code() {
        let member = method.method;
        let is_candidate = member.access & ACC_PUBLIC != 0
            && matches!(&*member.name, "next" | "hasNext")
            && member.descriptor.starts_with("()");
        if !is_candidate {
            continue;
        }
        let outline = outline(&method)?;
        is_endless |= outline.always_returns_true;
        if member.name == "next" && !outline.handles_end {
            let priority = if outline.has_call { LOW_PRIORITY } else { NORMAL_PRIORITY };
            let line = method.accumulated_line_at(outline.last_pc);
            found.add(method.bug("IT_NO_SUCH_ELEMENT", priority), line, bugs);
        }
    }
    if !is_endless {
        found.report(bugs);
    }
    Ok(())
}

fn outline(method: &MethodContext) -> Result<Outline> {
    let mut outline = Outline::default();
    let mut previous = op::NOP;
    let mut has_branch = false;
    for instruction in method.instructions() {
        let instruction = instruction?;
        match instruction.opcode {
            op::NEW => {
                let created = method.class.class.constants.class_name(instruction.index())?;
                outline.handles_end |= created == "java/util/NoSuchElementException";
            }
            op::INVOKESPECIAL | op::INVOKEVIRTUAL | op::INVOKEINTERFACE => {
                outline.has_call = true;
                let name = method.member(&instruction)?.name.to_lowercase();
                outline.handles_end |= name.contains("next") || name.contains("previous");
            }
            op::IRETURN if previous == op::ICONST_1 && !has_branch => {
                outline.always_returns_true = true;
            }
            _ => {}
        }
        has_branch |= instruction.is_jump();
        previous = instruction.opcode;
        outline.last_pc = instruction.pc;
    }
    Ok(outline)
}
