//! Port of `FindVulnerableSecurityCheckMethods`: security checks that a subclass can override.

use super::context::{ClassContext, ACC_FINAL, ACC_PRIVATE};
use crate::bugs::{BugAnnotation, BugReporter, MethodAnnotation, NORMAL_PRIORITY};
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;

const SECURITY_CHECKS: [&str; 30] = [
    "checkAccept",
    "checkAccess",
    "checkAwtEventQueueAccess",
    "checkConnect",
    "checkCreateClassLoader",
    "checkDelete",
    "checkExec",
    "checkExit",
    "checkLink",
    "checkListen",
    "checkMemberAccess",
    "checkMulticast",
    "checkPackageAccess",
    "checkPackageDefinition",
    "checkPermission",
    "checkPrintJobAccess",
    "checkPropertiesAccess",
    "checkRead",
    "checkSecurityAccess",
    "checkSetFactory",
    "checkSystemClipboardAccess",
    "checkTopLevelWindow",
    "checkWrite",
    "classDepth",
    "classLoaderDepth",
    "currentClassLoader",
    "currentLoadedClass",
    "getInCheck",
    "inClass",
    "inClassLoader",
];

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    if class.class.access & ACC_FINAL != 0 {
        return Ok(());
    }
    let overridable = class
        .methods_with_code()
        .filter(|method| method.method.access & (ACC_FINAL | ACC_PRIVATE) == 0);
    for method in overridable {
        let mut scan = method.stack_scan();
        while let Some(at) = scan.next()? {
            if !matches!(at.opcode(), op::INVOKEVIRTUAL..=op::INVOKEINTERFACE) {
                continue;
            }
            let Some(called) = at.found_method().ok().flatten() else { continue };
            if called.id.class == "java/lang/SecurityManager"
                && SECURITY_CHECKS.contains(&called.id.name.as_str())
            {
                let kind = "VSC_VULNERABLE_SECURITY_CHECK_METHODS";
                let mut bug = class.bug_in_method(kind, NORMAL_PRIORITY, method.method);
                bug.annotations.push(class.known_method(&called.id, MethodAnnotation::DEFAULT_ROLE));
                let line = method.source_line_at(at.instruction.pc);
                bug.annotations.push(BugAnnotation::SourceLine(line));
                bugs.report(bug);
            }
        }
    }
    Ok(())
}
