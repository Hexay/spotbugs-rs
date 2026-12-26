//! Port of `BadAppletConstructor`: applet constructors that need the applet stub.

use super::context::ClassContext;
use crate::bugs::{BugReporter, NORMAL_PRIORITY};
use crate::classfile::instructions::{op, Instructions};
use crate::classfile::reader::Result;

const APPLET: &str = "java/applet/Applet";

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    let classes = &class.shared.classes;
    let superclasses = bugs.check_class(classes.superclasses(class.class)).unwrap_or_default();
    let is_applet = class.class.name == APPLET || superclasses.iter().any(|c| c.name == APPLET);
    if !is_applet || classes.java_class(APPLET).is_err() {
        return Ok(());
    }
    for method in class.methods_with_code().filter(|m| m.method.name == "<init>") {
        for instruction in Instructions::new(&method.code.bytecode) {
            let instruction = instruction?;
            if instruction.opcode != op::INVOKEVIRTUAL {
                continue;
            }
            let called = class.class.constants.member(instruction.index())?;
            if matches!(
                (called.name, called.descriptor),
                ("getDocumentBase" | "getCodeBase", "()Ljava/net/URL;")
                    | ("getAppletContext", "()Ljava/applet/AppletContext;")
                    | ("getParameter", "(Ljava/lang/String;)Ljava/lang/String;")
            ) {
                let kind = "BAC_BAD_APPLET_CONSTRUCTOR";
                bugs.report(method.bug_at(kind, NORMAL_PRIORITY, instruction.pc));
            }
        }
    }
    Ok(())
}
