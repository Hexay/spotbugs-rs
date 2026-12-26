//! Port of `ReflectiveClasses`: classes that may be used through reflection.

use super::context::ClassContext;
use crate::bugs::BugReporter;
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::classfile::Constant;

/// Notes the classes at once, because `FieldItemSummary` needs them at the end of the same pass.
pub fn visit(class: &ClassContext, _: &mut BugReporter) -> Result<()> {
    let constants = &class.class.constants;
    let mut reflective = class.shared.reflective_classes.borrow_mut();
    reflective.insert("java/lang/System".to_owned());
    for method in class.methods_with_code() {
        let mut loaded_text = None;
        for instruction in method.instructions() {
            let instruction = instruction?;
            if instruction.opcode == op::INVOKESTATIC {
                let called = method.member(&instruction)?;
                if let (Some(text), "java/lang/Class", "forName") =
                    (loaded_text, called.class, called.name)
                {
                    reflective.insert(str::replace(text, '.', "/"));
                }
            }
            loaded_text = None;
            match instruction.loaded_index().map(|index| constants.get(index)).transpose()? {
                Some(Constant::Class(name)) => {
                    reflective.insert(constants.utf8(*name)?.to_owned());
                }
                Some(Constant::String(text)) => loaded_text = Some(constants.utf8(*text)?),
                _ => {}
            }
        }
    }
    Ok(())
}
