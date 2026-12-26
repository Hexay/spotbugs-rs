//! Where anonymous classes are created and what their instances are stored in.

use std::collections::HashMap;

use crate::bugs::{BugAnnotation, SourceLine};
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::detect::method_context::MethodContext;
use crate::stack::{At, OpcodeStack};

/// By dotted name.
#[derive(Default)]
pub struct AnonymousClasses(HashMap<String, Vec<BugAnnotation>>);

impl AnonymousClasses {
    pub fn note(&mut self, method: &MethodContext, at: &At, stack: &OpcodeStack) -> Result<()> {
        let pc = at.pc() as usize;
        match at.opcode() {
            op::INVOKESPECIAL => {
                let called = method.member(&at.instruction)?;
                if called.name == "<init>" && is_anonymous(called.class) {
                    let line: SourceLine = method.source_line_at(pc);
                    let created = vec![
                        BugAnnotation::Class(method.class.annotation()),
                        BugAnnotation::Method(method.class.method_annotation(method.method)),
                        BugAnnotation::SourceLine(line),
                    ];
                    self.0.insert(called.class.replace('/', "."), created);
                }
            }
            op::PUTFIELD | op::ASTORE | op::ASTORE_0..=op::ASTORE_3 => {
                let item = stack.item(0);
                let item = item.borrow();
                let Some(created) = item.returned_by().filter(|m| m.name == "<init>") else {
                    return Ok(());
                };
                if !is_anonymous(&created.class) {
                    return Ok(());
                }
                let target = if at.opcode() == op::PUTFIELD {
                    let field = method.member(&at.instruction)?;
                    BugAnnotation::Field(method.class.referenced_field(field, false))
                } else {
                    let register = at.instruction.register().map_or(-1, i32::from);
                    let next = at.instruction.next_pc() as i32;
                    BugAnnotation::LocalVariable(method.local_variable(register, at.pc(), next))
                };
                self.0.entry(created.class.replace('/', ".")).or_default().push(target);
            }
            _ => {}
        }
        Ok(())
    }

    pub fn take(&mut self, dotted: &str) -> Option<Vec<BugAnnotation>> {
        self.0.remove(dotted)
    }
}

/// `ClassName.isAnonymous`
fn is_anonymous(name: &str) -> bool {
    let number = name.rsplit_once('$').map_or("", |(_, number)| number);
    !number.is_empty() && number.chars().all(char::is_numeric)
}
