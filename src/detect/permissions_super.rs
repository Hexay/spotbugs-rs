//! Port of `PermissionsSuper`: class loaders whose `getPermissions` ignores the superclass.

use super::context::ClassContext;
use crate::bugs::{BugAccumulator, BugReporter, NORMAL_PRIORITY};
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;

const LOADER: &str = "java/security/SecureClassLoader";
const DESCRIPTOR: &str = "(Ljava/security/CodeSource;)Ljava/security/PermissionCollection;";

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    let classes = &class.shared.classes;
    let superclasses = classes.problems.check(classes.superclasses(class.class));
    let Some(superclasses) = superclasses else { return Ok(()) };
    if class.class.name != LOADER && superclasses.iter().all(|c| c.name != LOADER) {
        return Ok(());
    }
    let mut found = BugAccumulator::default();
    for method in class.methods_with_code().filter(|m| m.method.descriptor == DESCRIPTOR) {
        let mut scan = method.stack_scan();
        while let Some(at) = scan.next()? {
            if at.opcode() != op::ARETURN {
                continue;
            }
            let returned = scan.stack.item(0);
            let returned = returned.borrow();
            let comes_from_super = returned.returned_by().is_some_and(|origin| {
                superclasses.iter().any(|c| c.name == origin.class)
                    && origin.name == method.method.name
                    && origin.descriptor == method.method.descriptor
            });
            if !comes_from_super {
                let bug = method.bug("PERM_SUPER_NOT_CALLED_IN_GETPERMISSIONS", NORMAL_PRIORITY);
                found.add(bug, method.accumulated_line_at(at.instruction.pc), bugs);
            }
        }
    }
    found.report(bugs);
    Ok(())
}
