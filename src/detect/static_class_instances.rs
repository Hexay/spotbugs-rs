//! Port of `InstantiateStaticClass`: instances of classes with only static members.

use super::context::{is_synthetic, ClassContext, ACC_PRIVATE, ACC_STATIC};
use crate::bugs::{BugReporter, LOW_PRIORITY};
use crate::classfile::instructions::{op, Instructions};
use crate::classfile::reader::Result;
use crate::classfile::ClassFile;

const OBJECT: &str = "java/lang/Object";

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    for method in class.methods_with_code() {
        for instruction in Instructions::new(&method.code.bytecode) {
            let instruction = instruction?;
            if instruction.opcode != op::INVOKESPECIAL {
                continue;
            }
            let called = class.class.constants.member(instruction.index())?;
            if called.name != "<init>" || called.descriptor != "()V" || called.class == OBJECT {
                continue;
            }
            let is_expected = match method.method.name.as_str() {
                "<init>" => instruction.pc == 1,
                "<clinit>" => called.class == class.class.name,
                _ => false,
            };
            let created = class.shared.classes.get(called.class);
            if !is_expected && created.is_ok_and(|created| has_only_static_members(&created)) {
                let kind = "ISC_INSTANTIATE_STATIC_CLASS";
                bugs.report(method.bug_at(kind, LOW_PRIORITY, instruction.pc));
            }
        }
    }
    Ok(())
}

fn has_only_static_members(class: &ClassFile) -> bool {
    if !class.interfaces.is_empty() || class.superclass.as_deref() != Some(OBJECT) {
        return false;
    }
    let is_static = |access: u16| access & ACC_STATIC != 0;
    let mut methods = class.methods.iter().filter(|m| !is_static(m.access) || is_synthetic(m));
    let mut fields = class.fields.iter().filter(|f| !is_static(f.access));
    methods.all(|m| m.name == "<init>" && m.descriptor == "()V")
        && fields.all(|f| f.access & ACC_PRIVATE != 0)
        && (class.methods.iter().any(|m| is_static(m.access) && !is_synthetic(m))
            || class.fields.iter().any(|f| is_static(f.access)))
}
