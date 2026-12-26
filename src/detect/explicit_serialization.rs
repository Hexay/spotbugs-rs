//! Port of `ExplicitSerialization`: notes the classes whose objects the program serializes.

use super::context::{is_marked_synthetic, ClassContext, ACC_ABSTRACT, ACC_INTERFACE};
use crate::analysis::called_classes;
use crate::bugs::BugReporter;
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::classfile::MemberRef;

const OUTPUT: &str = "java/io/ObjectOutputStream";
const INPUT: &str = "java/io/ObjectInputStream";
const WRITE_OBJECT: MemberRef =
    MemberRef { class: OUTPUT, name: "writeObject", descriptor: "(Ljava/lang/Object;)V" };
const READ_OBJECT: MemberRef =
    MemberRef { class: INPUT, name: "readObject", descriptor: "()Ljava/lang/Object;" };

pub fn visit(class: &ClassContext, _: &mut BugReporter) -> Result<()> {
    let called = called_classes(class.class)?;
    if !called.contains(OUTPUT) && !called.contains(INPUT) {
        return Ok(());
    }
    for method in class.methods_with_code() {
        let mut scan = method.stack_scan();
        while let Some(at) = scan.next()? {
            match at.opcode() {
                op::INVOKEVIRTUAL => {
                    let called = at.found_method().ok().flatten();
                    if called.is_some_and(|called| called.id.as_ref() == WRITE_OBJECT) {
                        let signature = scan.stack.item(0).borrow().signature.clone();
                        let element = signature.trim_start_matches('[');
                        let name = element.strip_prefix('L').and_then(|s| s.strip_suffix(';'));
                        name.into_iter().for_each(|name| note(class, name));
                    }
                }
                op::CHECKCAST => {
                    let item = scan.stack.item(0);
                    let source = item.borrow().returned_by().cloned();
                    if source.is_some_and(|method| method.as_ref() == READ_OBJECT) {
                        note(class, class.class.constants.class_name(at.instruction.index())?);
                    }
                }
                _ => {}
            }
        }
    }
    Ok(())
}

fn note(class: &ClassContext, name: &str) {
    let shared = class.shared;
    if !shared.classes.is_subtype(name, "java/io/Serializable") {
        return;
    }
    let Ok(serialized) = shared.classes.get(name) else { return };
    let access = serialized.source_access();
    if access & (ACC_INTERFACE | ACC_ABSTRACT) == 0
        && !is_marked_synthetic(access, &serialized.attributes)
    {
        shared.field_uses.borrow_mut().serialized_classes.insert(name.to_owned());
    }
}
