//! Port of `SynchronizationOnSharedBuiltinConstant`: locks that unrelated code may share.

use super::context::{ClassContext, ACC_VOLATILE};
use super::method_context::MethodContext;
use crate::bugs::{
    BugAccumulator, BugAnnotation, BugInstance, BugReporter, StringAnnotation, HIGH_PRIORITY,
    NORMAL_PRIORITY,
};
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::stack::{Constant, Item};

const BOOLEAN: &str = "Ljava/lang/Boolean;";
const BOXED_TYPES: [&str; 8] = [
    BOOLEAN,
    "Ljava/lang/Double;",
    "Ljava/lang/Float;",
    "Ljava/lang/Byte;",
    "Ljava/lang/Character;",
    "Ljava/lang/Short;",
    "Ljava/lang/Integer;",
    "Ljava/lang/Long;",
];

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    for method in class.methods_with_code() {
        let mut found = BugAccumulator::default();
        let mut scan = method.stack_scan();
        while let Some(at) = scan.next()? {
            if at.opcode() == op::MONITORENTER {
                let pc = at.instruction.pc;
                if let Some(bug) = describe(&method, &scan.stack.item(0).borrow(), pc) {
                    found.add(bug, method.accumulated_line_at(pc), bugs);
                }
            }
        }
        found.report(bugs);
    }
    Ok(())
}

fn describe(method: &MethodContext, lock: &Item, pc: usize) -> Option<BugInstance> {
    let signature = &*lock.signature;
    let assigned_by = method_that_makes_values(method, lock);
    if signature == "Ljava/lang/String;" {
        if assigned_by.as_deref() == Some("intern") {
            return Some(method.bug("DL_SYNCHRONIZATION_ON_INTERNED_STRING", NORMAL_PRIORITY));
        }
        let Some(Constant::String(text)) = &lock.constant else { return None };
        let mut bug = method.bug("DL_SYNCHRONIZATION_ON_SHARED_CONSTANT", NORMAL_PRIORITY);
        if !text.is_empty() && text.bytes().all(|b| b.is_ascii_alphanumeric()) {
            let value = text.to_string();
            let role = StringAnnotation::CONSTANT_ROLE;
            bug.annotations.push(BugAnnotation::String(StringAnnotation { value, role }));
        }
        return Some(bug);
    }
    if !BOXED_TYPES.contains(&signature) {
        return None;
    }
    let is_unshared = assigned_by.as_deref() == Some("<init>");
    let (kind, priority) = match signature {
        _ if is_unshared => ("DL_SYNCHRONIZATION_ON_UNSHARED_BOXED_PRIMITIVE", NORMAL_PRIORITY),
        BOOLEAN => ("DL_SYNCHRONIZATION_ON_BOOLEAN", HIGH_PRIORITY),
        _ => ("DL_SYNCHRONIZATION_ON_BOXED_PRIMITIVE", NORMAL_PRIORITY),
    };
    let mut bug = method.bug(kind, priority);
    if is_unshared || signature != BOOLEAN {
        bug.annotations.push(method.class.type_annotation(signature));
    }
    bug.annotations.extend(lock.field().map(|field| method.class.known_field(field)));
    bug.annotations.extend(method.optional_local(lock, pc));
    Some(bug)
}

/// The name of the method whose result the program stores in the field that holds the lock.
fn method_that_makes_values(method: &MethodContext, lock: &Item) -> Option<String> {
    let field = lock.field()?;
    let shared = method.class.shared;
    let declared = shared.classes.find_field(field.as_ref(), field.is_static);
    if declared.is_some_and(|declared| declared.access & ACC_VOLATILE != 0) {
        return None;
    }
    let value = shared.stack.fields.known_value(field)?;
    let name = value.borrow().returned_by().map(|method| method.name.clone());
    name
}
