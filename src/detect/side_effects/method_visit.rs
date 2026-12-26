use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use super::class_visit::ClassVisit;
use super::graph::Summary;
use super::known::{changed_argument, is_new};
use super::{referenced_method, Call, MethodId, Status, Target};
use crate::analysis::MemberId;
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::classfile::MemberRef;
use crate::detect::method_context::MethodContext;
use crate::stack::{argument_count, At, OpcodeStack};

const FIELD_STORE: MemberRef =
    MemberRef { class: "java/lang/Object", name: "putField", descriptor: "(Ljava/lang/Object;)V" };
const ARRAY_STORE: MemberRef =
    MemberRef { class: "java/lang/Array", name: "set", descriptor: "(ILjava/lang/Object;)V" };

const ALLOWED_EXCEPTIONS: &[&str] = &[
    "java/lang/InternalError",
    "java/lang/ArrayIndexOutOfBoundsException",
    "java/lang/StringIndexOutOfBoundsException",
    "java/lang/IndexOutOfBoundsException",
];

struct MethodVisit<'a, 'b> {
    class_visit: &'a mut ClassVisit<'b>,
    statuses: &'a HashMap<MethodId, Status>,
    method: &'a MethodContext<'a>,
    id: &'a MethodId,
    summary: &'a mut Summary,
    /// Registers with exceptions that a `finally` block throws again.
    rethrown: HashSet<i32>,
}

pub fn visit(
    class_visit: &mut ClassVisit,
    statuses: &HashMap<MethodId, Status>,
    method: &MethodContext,
    id: &MethodId,
    summary: &mut Summary,
) -> Result<()> {
    let rethrown = HashSet::new();
    let mut visit = MethodVisit { class_visit, statuses, method, id, summary, rethrown };
    let mut scan = method.stack_scan();
    while let Some(at) = scan.next()? {
        if at.opcode() == op::PUTFIELD {
            visit.check_field_value(&at, &scan.stack)?;
        }
        if visit.summary.status == Status::SideEffect {
            // The original leaves the method, so that nothing more is learned about its jumps.
            if visit.class_visit.allowed_fields.is_empty() {
                return Ok(());
            }
            continue;
        }
        visit.visit_instruction(&at, &scan.stack)?;
    }
    Ok(())
}

impl MethodVisit<'_, '_> {
    fn check_field_value(&mut self, at: &At, stack: &OpcodeStack) -> Result<()> {
        let classes = &self.method.class.shared.classes;
        let field = referenced_method(self.method.member(&at.instruction)?, false);
        let value = stack.item(0);
        let value = value.borrow();
        if stack.item(1).borrow().register == 0 && !is_new(&value, classes) && !value.is_null {
            self.class_visit.allowed_fields.remove(&field);
        }
        Ok(())
    }

    fn visit_instruction(&mut self, at: &At, stack: &OpcodeStack) -> Result<()> {
        let is_initializer = self.id.name == "<clinit>";
        match at.opcode() {
            op::ASTORE | op::ASTORE_0..=op::ASTORE_3 => {
                let mut handlers = self.method.code.handlers.iter();
                let pc = at.instruction.pc;
                if handlers.any(|h| h.catch_type == 0 && usize::from(h.handler_pc) == pc) {
                    self.rethrown.extend(at.instruction.register().map(i32::from));
                }
            }
            op::ATHROW => self.visit_throw(stack),
            op::PUTSTATIC => {
                let field = self.method.member(&at.instruction)?;
                if !is_initializer || field.class != self.id.class {
                    self.summary.status = Status::SideEffect;
                }
            }
            op::INVOKEDYNAMIC => self.summary.status = Status::SideEffect,
            op::PUTFIELD => self.add_call(referenced_method(FIELD_STORE, false), stack),
            op::IASTORE..=op::SASTORE => {
                self.add_call(referenced_method(ARRAY_STORE, false), stack);
            }
            op::INVOKESTATIC => {
                let method = referenced_method(self.method.member(&at.instruction)?, true);
                if !self.changes_only_new_objects(&method, stack) {
                    let call = Call { method, target: Target::Other };
                    self.summary.add_call(call, self.statuses, None);
                }
            }
            op::INVOKEVIRTUAL | op::INVOKESPECIAL | op::INVOKEINTERFACE => {
                let named = referenced_method(self.method.member(&at.instruction)?, false);
                if !self.changes_only_new_objects(&named, stack) {
                    let found = at.found_method().ok().flatten();
                    self.add_call(found.map_or(named, |method| Rc::new(method.id)), stack);
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn visit_throw(&mut self, stack: &OpcodeStack) {
        let item = stack.item(0);
        let item = item.borrow();
        if self.rethrown.remove(&item.register) {
            return;
        }
        self.summary.may_be_useless = false;
        let class = item.signature.strip_prefix('L').and_then(|s| s.strip_suffix(';'));
        let is_known = |class: &str| self.method.class.shared.classes.get(class).is_ok();
        if !class.is_some_and(|class| ALLOWED_EXCEPTIONS.contains(&class) && is_known(class)) {
            self.summary.status = Status::SideEffect;
        }
    }

    fn changes_only_new_objects(&self, method: &MethodId, stack: &OpcodeStack) -> bool {
        let classes = &self.method.class.shared.classes;
        changed_argument(method, classes).is_some_and(|argument| {
            let offset = argument_count(&method.descriptor) - argument - 1;
            is_new(&stack.item(offset).borrow(), classes)
        })
    }

    fn add_call(&mut self, method: MethodId, stack: &OpcodeStack) {
        let target = self.target(argument_count(&method.descriptor), stack);
        self.summary.add_call(Call { method, target }, self.statuses, None);
    }

    /// `getMethodCall`: which object a call may change.
    fn target(&mut self, arguments: usize, stack: &OpcodeStack) -> Target {
        let object = stack.item(arguments);
        let object = object.borrow();
        if is_new(&object, &self.method.class.shared.classes) {
            return Target::New;
        }
        if object.register == 0 && !self.id.is_static {
            return if self.id.name == "<init>" { Target::New } else { Target::This };
        }
        let Some(field) = object.field() else { return Target::Other };
        if self.id.name == "<clinit>" && field.is_static && field.class == self.id.class {
            return Target::New;
        }
        let field = MemberId { is_resolved: true, ..field.clone() };
        match self.class_visit.allowed_fields.get(&field) {
            Some(field) if !self.id.is_static && object.field_loaded_from_register == 0 => {
                let field = field.clone();
                if !self.class_visit.changing_methods.contains(self.id) {
                    self.class_visit.changing_methods.push(self.id.clone());
                }
                Target::Field(field)
            }
            _ => Target::Other,
        }
    }
}
