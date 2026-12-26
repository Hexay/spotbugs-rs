//! Port of `MultithreadedInstanceAccess`: servlets and Struts actions that write their fields.

use std::collections::HashSet;

use super::context::{ClassContext, ACC_STATIC};
use crate::bugs::{BugAnnotation, BugInstance, BugReporter, LOW_PRIORITY};
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::java::JavaHashMap;

const ACTION: &str = "org/apache/struts/action/Action";
const SHARED_CLASSES: [&str; 3] = [ACTION, "javax/servlet/Servlet", "jakarta/servlet/Servlet"];

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    let Some(shared_class) = shared_class(class) else { return Ok(()) };
    let kind = match shared_class {
        ACTION => "MTIA_SUSPECT_STRUTS_INSTANCE_FIELD",
        _ => "MTIA_SUSPECT_SERVLET_INSTANCE_FIELD",
    };
    let methods = class.methods_with_code();
    for method in methods.filter(|m| !matches!(m.method.name.as_str(), "<init>" | "init")) {
        let mut locks = 0;
        let mut is_writing = false;
        let mut reported = HashSet::new();
        let mut scan = method.stack_scan();
        while let Some(at) = scan.next_instruction()? {
            // The flag is out of date where the stack is unknown.
            if !scan.stack.is_top() {
                locks += i32::from(at.opcode() == op::MONITORENTER);
                locks -= i32::from(at.opcode() == op::MONITOREXIT);
                is_writing = at.opcode() == op::PUTFIELD;
            }
            let is_access = matches!(at.opcode(), op::GETSTATIC..=op::PUTFIELD);
            if !is_access || locks > 0 || !is_writing {
                continue;
            }
            let field = class.class.constants.member(at.instruction.index())?;
            let declared = class.class.fields.iter().find(|f| f.name == field.name);
            if field.class == class.class.name
                && declared.is_some_and(|f| f.access & ACC_STATIC == 0)
                && reported.insert(field.name)
            {
                let mut bug = BugInstance::new(kind, LOW_PRIORITY);
                let line = method.source_line_at(at.instruction.pc);
                bug.annotations.extend([
                    BugAnnotation::Field(class.referenced_field(field, false)),
                    BugAnnotation::Class(class.annotation()),
                    BugAnnotation::SourceLine(line),
                ]);
                bugs.report(bug);
            }
        }
    }
    Ok(())
}

/// The supertype whose instances are used by several threads.
fn shared_class(class: &ClassContext) -> Option<&'static str> {
    let superclass = class.class.superclass.as_deref()?;
    if superclass == "java/lang/Object" {
        return None;
    }
    if let Some(shared) = SHARED_CLASSES.into_iter().find(|name| *name == superclass) {
        return Some(shared);
    }
    let classes = &class.shared.classes;
    let mut candidates = JavaHashMap::new();
    for name in SHARED_CLASSES.into_iter().filter(|name| classes.java_class(name).is_ok()) {
        candidates.insert(name.replace('/', "."), name);
    }
    for (_, &name) in candidates.iter() {
        let is_instance = match name {
            ACTION => {
                classes.superclasses(class.class).map(|all| all.iter().any(|c| c.name == ACTION))
            }
            interface => classes.implements(&class.class.name, interface),
        };
        // A missing class ends the search.
        if is_instance.ok()? {
            return Some(name);
        }
    }
    None
}
