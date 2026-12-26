//! Port of `InheritanceUnsafeGetResource`.

use super::context::{ClassContext, ACC_FINAL, ACC_PROTECTED, ACC_PUBLIC, ACC_STATIC};
use crate::bugs::{BugReporter, LOW_PRIORITY, NORMAL_PRIORITY};
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::classfile::Constant;

/// Only reports the first call in each class.
pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    let constants = &class.class.constants;
    let access = class.class.access;
    let is_inheritable = access & ACC_FINAL == 0 && access & (ACC_PUBLIC | ACC_PROTECTED) != 0;
    for method in class.methods_with_code() {
        let can_be_inherited = is_inheritable && method.method.access & ACC_STATIC == 0;
        let mut has_this = false;
        let mut class_loaded_at = None;
        let mut loaded_text = None;
        let mut previous = op::NOP;
        for instruction in method.instructions() {
            let instruction = instruction?;
            match instruction.opcode {
                op::LDC => match constants.get(instruction.operands[0].into())? {
                    Constant::Class(_) => class_loaded_at = None,
                    Constant::String(text) => loaded_text = Some(constants.utf8(*text)?),
                    _ => {}
                },
                op::ALOAD_0 => has_this = true,
                op::INVOKEVIRTUAL => {
                    let called = method.member(&instruction)?;
                    let is_recent = class_loaded_at.is_some_and(|pc| pc + 10 >= instruction.pc);
                    if called.class == "java/lang/Class"
                        && matches!(called.name, "getResource" | "getResourceAsStream")
                        && is_recent
                    {
                        let is_absolute = previous == op::LDC
                            && loaded_text.is_some_and(|text| text.starts_with('/'));
                        let priority =
                            if is_absolute { LOW_PRIORITY } else { relative_priority(class) };
                        let kind = "UI_INHERITANCE_UNSAFE_GETRESOURCE";
                        bugs.report(method.bug_at(kind, priority, instruction.pc));
                        return Ok(());
                    }
                    if has_this
                        && can_be_inherited
                        && (called.name, called.descriptor) == ("getClass", "()Ljava/lang/Class;")
                    {
                        class_loaded_at = Some(instruction.pc);
                    }
                    has_this = false;
                }
                _ => has_this = false,
            }
            if instruction.opcode != op::LDC {
                loaded_text = None;
            }
            previous = instruction.opcode;
        }
    }
    Ok(())
}

fn relative_priority(class: &ClassContext) -> i32 {
    let shared = class.shared;
    let name = &class.class.name;
    if shared.subtypes.direct(&shared.classes, name).is_empty() {
        return NORMAL_PRIORITY + 1;
    }
    let is_elsewhere = |subtype: &String| package_of(subtype) != package_of(name);
    let is_used_elsewhere = shared.subtypes.all(&shared.classes, name).iter().any(is_elsewhere);
    NORMAL_PRIORITY - i32::from(is_used_elsewhere)
}

fn package_of(class: &str) -> &str {
    class.rsplit_once('/').map_or("", |(package, _)| package)
}
