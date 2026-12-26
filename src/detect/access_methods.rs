//! Port of `BuildAccessMethodsDatabase`: which methods call the compiler's `access$` methods.

use std::collections::HashMap;

use super::context::ClassContext;
use crate::bugs::{BugReporter, ClassAnnotation, MethodAnnotation};
use crate::classfile::instructions::{op, Instructions};
use crate::classfile::reader::Result;
use crate::classfile::MemberRef;

/// Class, name and descriptor; the class name is slashed.
type MethodKey = (String, String, String);

pub type Caller = (ClassAnnotation, MethodAnnotation);

#[derive(Default)]
pub struct AccessMethods {
    callers: HashMap<MethodKey, Vec<Caller>>,
}

impl AccessMethods {
    /// Methods that call the given method, or nothing if it is not an access method.
    pub fn callers(&self, class: &str, name: &str, descriptor: &str) -> &[Caller] {
        if !is_access_method(name) {
            return &[];
        }
        let key = (class.to_owned(), name.to_owned(), descriptor.to_owned());
        self.callers.get(&key).map_or(&[], Vec::as_slice)
    }

}

pub fn visit(found: &mut AccessMethods, class: &ClassContext, _: &mut BugReporter) -> Result<()> {
    let constants = &class.class.constants;
    for method in class.methods_with_code() {
        for instruction in Instructions::new(&method.code.bytecode) {
            let instruction = instruction?;
            if instruction.opcode != op::INVOKESTATIC {
                continue;
            }
            let called = constants.member(instruction.index())?;
            if is_access_method(called.name) {
                let MemberRef { class: owner, name, descriptor } = called;
                let key = (owner.to_owned(), name.to_owned(), descriptor.to_owned());
                let caller = (class.annotation(), class.method_annotation(method.method));
                found.callers.entry(key).or_default().push(caller);
            }
        }
    }
    Ok(())
}

fn is_access_method(name: &str) -> bool {
    name.starts_with("access$")
}
