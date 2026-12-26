//! Port of `UnnecessaryEnvUsage`: environment variables that have a portable system property.

use super::context::ClassContext;
use crate::analysis::MemberId;
use crate::bugs::{BugAccumulator, BugAnnotation, BugReporter, NORMAL_PRIORITY};
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::stack::Constant;

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    for method in class.methods_with_code() {
        let mut found = BugAccumulator::default();
        let mut scan = method.stack_scan();
        while let Some(at) = scan.next()? {
            if !matches!(at.opcode(), op::INVOKESTATIC | op::INVOKEINTERFACE) {
                continue;
            }
            let Ok(Some(called)) = at.found_method() else { continue };
            let called = called.id;
            let reads_variable = is_getenv(&called, "(Ljava/lang/String;)Ljava/lang/String;")
                || called.class == "java/util/Map"
                    && called.name == "get"
                    && called.descriptor == "(Ljava/lang/Object;)Ljava/lang/Object;"
                    && scan.stack.depth() >= 2
                    && scan
                        .stack
                        .item(1)
                        .borrow()
                        .returned_by()
                        .is_some_and(|source| is_getenv(source, "()Ljava/util/Map;"));
            if !reads_variable {
                continue;
            }
            let variable = scan.stack.item(0).borrow().constant.clone();
            let Some(Constant::String(variable)) = variable else { continue };
            if let Some(property) = property_for(&variable) {
                let mut bug = method.bug("ENV_USE_PROPERTY_INSTEAD_OF_ENV", NORMAL_PRIORITY);
                bug.annotations.extend([&*variable, property].map(BugAnnotation::string));
                found.add(bug, method.accumulated_line_at(at.instruction.pc), bugs);
            }
        }
        found.report(bugs);
    }
    Ok(())
}

fn is_getenv(method: &MemberId, descriptor: &str) -> bool {
    method.class == "java/lang/System"
        && method.name == "getenv"
        && method.descriptor == descriptor
}

fn property_for(variable: &str) -> Option<&'static str> {
    Some(match variable {
        "JAVA_HOME" => "java.home",
        "JAVA_VERSION" => "java.version",
        "TEMP" | "TMP" => "java.io.tmpdir",
        "PROCESSOR_ARCHITECTURE" => "os.arch",
        "OS" => "os.name",
        "USER" | "USERNAME" => "user.name",
        "HOME" | "HOMEPATH" => "user.home",
        "CD" | "PWD" => "user.dir",
        _ => return None,
    })
}
