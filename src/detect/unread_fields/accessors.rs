//! Finding out which handles and updaters stand for which fields.

use super::method_visit::MethodVisit;
use super::reflective_access::{lookup_access, Access, Accessor};
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::classfile::MemberRef;
use crate::stack::{argument_count, At, Constant, OpcodeStack};

/// A field that code looks up by name. The class is slashed or dotted.
struct Target {
    class: String,
    name: String,
    descriptor: String,
    is_static: bool,
    access: Access,
}

impl MethodVisit<'_, '_> {
    /// Only follows handles that are stored in a static field right after their creation.
    pub(super) fn track_accessors(&mut self, at: &At, stack: &OpcodeStack) -> Result<()> {
        let opcode = at.opcode();
        if opcode == op::PUTSTATIC {
            if let Some(accessor) = self.accessor.take_if(|a| a.stored_at == at.pc()) {
                if let Ok(handle) = at.field() {
                    self.all.reflective.declare(handle, accessor);
                }
            }
        }
        if !matches!(opcode, op::INVOKESTATIC | op::INVOKEVIRTUAL) {
            return Ok(());
        }
        let called = self.method.member(&at.instruction)?;
        let target = match opcode {
            op::INVOKESTATIC => updater_target(called, stack),
            _ => lookup_target(called, stack),
        };
        if let Some(target) = target {
            self.accessor = Some(self.accessor_for(target, at));
        }
        let arguments = argument_count(called.descriptor);
        if opcode == op::INVOKEVIRTUAL && is_handle(called.class) && stack.depth() > arguments {
            if let Some(handle) = stack.item(arguments).borrow().field() {
                self.all.reflective.invoke(handle.clone(), called.class, called.name);
            }
        }
        Ok(())
    }

    fn accessor_for(&self, target: Target, at: &At) -> Accessor {
        let Target { class, name, descriptor, is_static, access } = target;
        let class = class.replace('.', "/");
        let field = MemberRef { class: &class, name: &name, descriptor: &descriptor };
        let shared = self.method.class.shared;
        let field = shared.stack.members.field(&shared.classes, field, is_static);
        let line = self.method.source_line_at(at.pc() as usize);
        Accessor::new(field, access, line, at.instruction.next_pc() as i32)
    }
}

fn is_handle(class: &str) -> bool {
    updater_kind(class).is_some()
        || matches!(class, "java/lang/invoke/MethodHandle" | "java/lang/invoke/VarHandle")
}

/// `Reference`, `Integer` or `Long`
fn updater_kind(class: &str) -> Option<&str> {
    let kind = class.strip_prefix("java/util/concurrent/atomic/Atomic")?;
    let kind = kind.strip_suffix("FieldUpdater")?;
    matches!(kind, "Reference" | "Integer" | "Long").then_some(kind)
}

fn updater_target(called: MemberRef, stack: &OpcodeStack) -> Option<Target> {
    let kind = updater_kind(called.class).filter(|_| called.name == "newUpdater")?;
    let (class_at, descriptor) = match kind {
        "Reference" => (2, descriptor_of(&text(stack, 1)?)),
        "Integer" => (1, "I".to_owned()),
        _ => (1, "J".to_owned()),
    };
    let (class, name) = (text(stack, class_at)?, text(stack, 0)?);
    Some(Target { class, name, descriptor, is_static: false, access: Access::Both })
}

fn lookup_target(called: MemberRef, stack: &OpcodeStack) -> Option<Target> {
    if called.class != "java/lang/invoke/MethodHandles$Lookup" {
        return None;
    }
    let access = lookup_access(called.name, called.descriptor)?;
    let (class, name) = (text(stack, 2)?, text(stack, 1)?);
    let is_static = called.name.starts_with("findStatic");
    Some(Target { class, name, descriptor: type_on_top(stack)?, is_static, access })
}

/// `resolveFieldSignature`: the descriptor of the type whose class object is on top of the stack.
fn type_on_top(stack: &OpcodeStack) -> Option<String> {
    if let Some(field) = stack.item(0).borrow().field() {
        // `Integer.TYPE` and the like
        let primitive = match field.class.strip_prefix("java/lang/")? {
            "Integer" => "I",
            "Float" => "F",
            "Double" => "D",
            "Long" => "J",
            "Byte" => "B",
            "Character" => "C",
            "Short" => "S",
            "Boolean" => "Z",
            _ => return None,
        };
        return Some(primitive.to_owned());
    }
    let name = text(stack, 0).filter(|name| !name.is_empty())?;
    let is_primitive = matches!(name.as_str(), "B" | "C" | "D" | "F" | "I" | "J" | "S" | "Z");
    Some(if is_primitive { name } else { descriptor_of(&name) })
}

/// `ClassName.toSignature`
fn descriptor_of(class: &str) -> String {
    if class.starts_with('[') || class.ends_with(';') {
        return class.to_owned();
    }
    format!("L{class};")
}

fn text(stack: &OpcodeStack, offset: usize) -> Option<String> {
    match &stack.item(offset).borrow().constant {
        Some(Constant::String(text)) => Some(text.to_string()),
        _ => None,
    }
}
