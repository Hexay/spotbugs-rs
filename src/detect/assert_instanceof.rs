//! Port of `DontAssertInstanceofInTests`.

use super::context::ClassContext;
use crate::bugs::{BugInstance, BugReporter, NORMAL_PRIORITY};
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;

const TESTS: [&str; 2] = ["Lorg/junit/Test;", "Lorg/junit/jupiter/api/Test;"];

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    for method in class.methods_with_code() {
        let annotations = class.java_annotations(&method.method.attributes);
        if !annotations.iter().any(|a| TESTS.contains(&&*a.descriptor)) {
            continue;
        }
        let mut tested_type = "";
        let mut scan = method.stack_scan();
        while let Some(at) = scan.next()? {
            if at.opcode() == op::INSTANCEOF {
                tested_type = class.class.constants.class_name(at.instruction.index())?;
            } else if at.opcode() == op::INVOKESTATIC && at.previous[0] == op::INSTANCEOF {
                let called = method.member(&at.instruction)?;
                // The class of JUnit 5 is misspelled in the original.
                let is_junit = called.class == "org/junit/Assert"
                    || called.class == "org/junit/jupiter/api/Assertion";
                if is_junit && called.name == "assertTrue" {
                    let kind = "JUA_DONT_ASSERT_INSTANCEOF_IN_TESTS";
                    let mut bug = BugInstance::new(kind, NORMAL_PRIORITY);
                    let descriptor = format!("L{tested_type};");
                    bug.annotations.push(class.type_annotation(&descriptor));
                    class.add_class_and_method(method.method, &mut bug);
                    method.add_line(at.instruction.pc, &mut bug);
                    bugs.report(bug);
                }
            }
        }
    }
    Ok(())
}
