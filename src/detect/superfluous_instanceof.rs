//! Port of `SuperfluousInstanceOf`: `instanceof` with the declared type of a variable.

use super::context::ClassContext;
use crate::bugs::{BugReporter, LOW_PRIORITY};
use crate::classfile::instructions::{op, Instructions};
use crate::classfile::reader::Result;
use crate::classfile::LocalVariable;

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    for method in class.methods_with_code() {
        let Some(variables) = method.code.local_variables() else { continue };
        let mut loaded = None;
        for instruction in Instructions::new(&method.code.bytecode) {
            let instruction = instruction?;
            // Of two loads in a row the original only notices the first.
            let Some(register) = loaded.take() else {
                if matches!(instruction.opcode, op::ALOAD | op::ALOAD_0..=op::ALOAD_3) {
                    loaded = instruction.register();
                }
                continue;
            };
            if instruction.opcode != op::INSTANCEOF {
                continue;
            }
            let tested = class.class.constants.class_name(instruction.index())?;
            let declared = variables.iter().find(|v| is_in_scope(v, register, instruction.pc));
            let declared = declared.and_then(|v| v.descriptor.strip_prefix('L')?.strip_suffix(';'));
            let Some(declared) = declared.filter(|_| !tested.starts_with('[')) else { continue };
            let is_instance = class.shared.classes.is_instance(declared, tested);
            if bugs.check_class(is_instance) == Some(true) {
                let kind = "SIO_SUPERFLUOUS_INSTANCEOF";
                bugs.report(method.bug_at(kind, LOW_PRIORITY, instruction.pc));
            }
        }
    }
    Ok(())
}

fn is_in_scope(variable: &LocalVariable, register: u16, pc: usize) -> bool {
    let start = usize::from(variable.start_pc);
    variable.index == register && (start..start + usize::from(variable.length)).contains(&pc)
}
