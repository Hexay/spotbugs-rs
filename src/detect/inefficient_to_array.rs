//! Port of `InefficientToArray`: `collection.toArray(new T[0])`.

use super::context::ClassContext;
use crate::bugs::{BugAccumulator, BugReporter, LOW_PRIORITY};
use crate::classfile::instructions::{op, Instructions};
use crate::classfile::reader::Result;

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    for method in class.methods_with_code() {
        let mut found = BugAccumulator::default();
        // The original skips the instruction after a partial match without starting over.
        let mut matched = 0;
        for instruction in Instructions::new(&method.code.bytecode) {
            let instruction = instruction?;
            matched = match (matched, instruction.opcode) {
                (0, op::ICONST_0) => 1,
                (1, op::ANEWARRAY) => 2,
                (2, op::INVOKEVIRTUAL | op::INVOKEINTERFACE) => {
                    let called = class.class.constants.member(instruction.index())?;
                    let is_collection =
                        || class.shared.classes.implements(called.class, "java/util/Collection");
                    if called.name == "toArray"
                        && called.descriptor == "([Ljava/lang/Object;)[Ljava/lang/Object;"
                        && bugs.check_class(is_collection()) == Some(true)
                    {
                        let bug = method.bug("ITA_INEFFICIENT_TO_ARRAY", LOW_PRIORITY);
                        found.add(bug, method.accumulated_line_at(instruction.pc), bugs);
                    }
                    0
                }
                _ => 0,
            };
        }
        found.report(bugs);
    }
    Ok(())
}
