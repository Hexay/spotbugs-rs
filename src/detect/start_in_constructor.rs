//! Port of `StartInConstructor`: constructors that start a thread.

use super::context::{ClassContext, ACC_FINAL, ACC_PROTECTED, ACC_PUBLIC};
use crate::bugs::{
    BugAccumulator, BugAnnotation, BugReporter, ClassAnnotation, HIGH_PRIORITY, LOW_PRIORITY,
    NORMAL_PRIORITY,
};
use crate::classfile::instructions::{op, Instructions};
use crate::classfile::reader::Result;

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    if class.class.access & (ACC_FINAL | ACC_PUBLIC) != ACC_PUBLIC {
        return Ok(());
    }
    let shared = class.shared;
    for method in class.methods_with_code() {
        let is_visible = method.method.access & (ACC_PUBLIC | ACC_PROTECTED) != 0;
        if method.method.name != "<init>" || !is_visible {
            continue;
        }
        let mut found = BugAccumulator::default();
        for instruction in Instructions::new(&method.code.bytecode) {
            let instruction = instruction?;
            if instruction.opcode != op::INVOKEVIRTUAL {
                continue;
            }
            let called = class.class.constants.member(instruction.index())?;
            if called.name != "start"
                || called.descriptor != "()V"
                || !shared.classes.is_subtype(called.class, "java/lang/Thread")
            {
                continue;
            }
            let is_near_end = instruction.pc + 4 >= method.code.bytecode.len();
            let priority = if is_near_end { LOW_PRIORITY } else { NORMAL_PRIORITY };
            let mut bug = method.bug("SC_START_IN_CTOR", priority);
            bug.annotations.push(BugAnnotation::Method(class.called_method(called, false)));
            for subclass in shared.subtypes.direct(&shared.classes, &class.class.name) {
                let role = ClassAnnotation::SUBCLASS_ROLE;
                bug.annotations.push(class.described_class(&subclass, role));
                bug.priority = HIGH_PRIORITY;
            }
            found.add(bug, method.accumulated_line_at(instruction.pc), bugs);
        }
        found.report(bugs);
    }
    Ok(())
}
