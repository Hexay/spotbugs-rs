//! Port of `SharedVariableAtomicityDetector`: changes of fields that other threads may miss or undo.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use super::context::{
    ClassContext, Shared, ACC_PRIVATE, ACC_STATIC, ACC_SYNTHETIC, ACC_VOLATILE,
};
use super::locked_sites::LockedSites;
use super::method_context::MethodContext;
use crate::analysis::{enclosing_class, FoundField, MemberId};
use crate::bugs::{BugAccumulator, BugInstance, BugReporter, SourceLine, NORMAL_PRIORITY};
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::classfile::{Member, MemberRef};
use crate::stack::{At, OpcodeStack};

type Id = Rc<MemberId>;

#[derive(Default)]
pub struct SharedVariables {
    /// The fields that each method reads without a lock.
    reads: HashMap<Id, HashSet<Id>>,
    /// The methods that call a method without a lock.
    callers: HashMap<Id, HashSet<Id>>,
    private_methods: HashSet<Id>,
    changes: Vec<Change>,
}

/// It is a bug if other methods read the field.
struct Change {
    bug: BugInstance,
    line: SourceLine,
    field: Id,
    method: Id,
}

/// What the value on its way into a field was made of.
#[derive(Default)]
struct Calculation {
    fields: HashSet<Id>,
    has_operation: bool,
}

pub fn visit(
    variables: &mut SharedVariables,
    class: &ClassContext,
    _: &mut BugReporter,
) -> Result<()> {
    let annotations = class.java_annotations(&class.class.attributes);
    if annotations.iter().any(|annotation| annotation.descriptor.ends_with("/NotThreadSafe;"))
        || !class.is_multithreaded()
    {
        return Ok(());
    }
    let methods: Vec<_> = class.methods_with_code().collect();
    let sites: Vec<_> = methods.iter().map(MethodContext::locked_sites).collect();
    let mut locked = LockedSites::default();
    for is_first_pass in [true, false] {
        for (method, sites) in methods.iter().zip(&sites) {
            locked = sites.clone().unwrap_or(locked);
            if matches!(method.method.name.as_str(), "<init>" | "<clinit>") {
                continue;
            }
            variables.visit_method(method, &locked, is_first_pass)?;
        }
    }
    Ok(())
}

impl SharedVariables {
    fn visit_method(
        &mut self,
        method: &MethodContext,
        locked: &LockedSites,
        is_first_pass: bool,
    ) -> Result<()> {
        let Member { name, descriptor, access, .. } = method.method;
        let member = MemberRef { class: &method.class.class.name, name, descriptor };
        let id: Id = MemberId::declared(member, access & ACC_STATIC != 0).into();
        if access & ACC_PRIVATE != 0 {
            self.private_methods.insert(id.clone());
        }
        let mut calculation = Calculation::default();
        let mut scan = method.stack_scan();
        while let Some(at) = scan.next()? {
            if locked.contains(&at.pc()) {
                continue;
            }
            if is_first_pass {
                self.note_use(method, &id, &at, &scan.stack);
            } else {
                self.changes.extend(calculation.follow(method, &id, &at, &scan.stack));
            }
        }
        Ok(())
    }

    /// `collectFieldReadsAndInnerMethodCalls`
    fn note_use(&mut self, method: &MethodContext, id: &Id, at: &At, stack: &OpcodeStack) {
        let class = method.class;
        match at.opcode() {
            op::GETFIELD | op::GETSTATIC => {
                let field = at.found_field().ok().flatten();
                self.note_read(class, id, field);
            }
            op::IFEQ..=op::IFLE => {
                for operand in 0..stack.depth().min(2) {
                    let item = stack.item(operand);
                    let field = item.borrow().field().map(|field| class.field_with_access(field));
                    self.note_read(class, id, field);
                }
            }
            op::INVOKEVIRTUAL..=op::INVOKEINTERFACE => {
                let called = at.found_method().ok().flatten().map(|called| Rc::new(called.id));
                if let Some(called) = called.filter(|called| called != id) {
                    self.callers.entry(called).or_default().insert(id.clone());
                }
            }
            _ => {}
        }
    }

    fn note_read(&mut self, class: &ClassContext, method: &Id, field: Option<FoundField>) {
        if let Some(field) = field.filter(|field| is_own_variable(class, field)) {
            self.reads.entry(method.clone()).or_default().insert(field.id);
        }
    }

    /// `hasNonSyncedNonPrivateCallToMethod`
    fn is_reachable(&self, method: &Id, visited: &mut Vec<Id>) -> bool {
        if !self.private_methods.contains(method) {
            return true;
        }
        let Some(callers) = self.callers.get(method) else { return false };
        if callers.iter().any(|caller| visited.contains(caller)) {
            return false;
        }
        callers.iter().any(|caller| {
            visited.push(caller.clone());
            let is_reachable = self.is_reachable(caller, visited);
            visited.pop();
            is_reachable
        })
    }

    fn is_shared(&self, change: &Change) -> bool {
        self.is_reachable(&change.method, &mut Vec::new())
            && self.reads.iter().any(|(method, fields)| {
                *method != change.method
                    && fields.contains(&change.field)
                    && self.is_reachable(method, &mut Vec::new())
            })
    }
}

impl Calculation {
    /// `checkAndReportBug`
    fn follow(
        &mut self,
        method: &MethodContext,
        id: &Id,
        at: &At,
        stack: &OpcodeStack,
    ) -> Option<Change> {
        match at.opcode() {
            op::GETFIELD | op::GETSTATIC => {
                let field = at.found_field().ok().flatten();
                let field = field.filter(|field| field.access & ACC_SYNTHETIC == 0);
                self.fields.extend(field.map(|field| field.id));
                None
            }
            op::PUTFIELD | op::PUTSTATIC => {
                let field = at.found_field().ok().flatten();
                let change = field.and_then(|field| self.change_of(field, method, id, at, stack));
                self.fields.clear();
                change
            }
            op::IADD..=op::LXOR => {
                self.has_operation |= !self.fields.is_empty();
                None
            }
            opcode => {
                if !is_part_of_calculation(opcode) {
                    *self = Self::default();
                }
                None
            }
        }
    }

    fn change_of(
        &self,
        field: FoundField,
        method: &MethodContext,
        id: &Id,
        at: &At,
        stack: &OpcodeStack,
    ) -> Option<Change> {
        let class = method.class;
        let is_of_this = || {
            let object = stack.item(1);
            let object = object.borrow();
            object.register == 0
                || object.field().is_some_and(|field| {
                    let access = class.field_with_access(field).access;
                    access & ACC_SYNTHETIC != 0 && field.name.starts_with("this$")
                })
        };
        if at.opcode() == op::PUTFIELD && !is_of_this() || !is_own_variable(class, &field) {
            return None;
        }
        let descriptor = field.id.descriptor.as_str();
        let is_primitive = is_primitive(descriptor);
        let kind = if self.has_operation
            && self.fields.contains(&field.id)
            && (is_primitive || is_boxed(descriptor))
        {
            "AT_NONATOMIC_OPERATIONS_ON_SHARED_VARIABLE"
        } else if field.access & ACC_VOLATILE != 0 || !is_primitive {
            return None;
        } else if matches!(descriptor, "D" | "J") {
            "AT_NONATOMIC_64BIT_PRIMITIVE"
        } else {
            "AT_STALE_THREAD_WRITE_OF_PRIMITIVE"
        };
        let mut bug = class.bug_in_method(kind, NORMAL_PRIORITY, method.method);
        bug.annotations.push(class.known_field(&field.id));
        let line = method.source_line_at(at.instruction.pc);
        Some(Change { bug, line, field: field.id, method: id.clone() })
    }
}

impl ClassContext<'_> {
    fn field_with_access(&self, field: &MemberId) -> FoundField {
        let Shared { classes, stack, .. } = self.shared;
        stack.members.field_with_access(classes, field.as_ref(), field.is_static)
    }
}

/// Whether the field can change and belongs to the class or one around it.
fn is_own_variable(class: &ClassContext, field: &FoundField) -> bool {
    if field.is_final() || field.access & ACC_SYNTHETIC != 0 {
        return false;
    }
    let mut enclosing = Some(class.class.name.clone());
    while let Some(name) = enclosing {
        if name == field.id.class {
            return true;
        }
        let classes = &class.shared.classes;
        let class = classes.problems.check(classes.get(&name));
        enclosing = class.and_then(|class| enclosing_class(&class).cloned());
    }
    false
}

/// Loads, constants and calls.
fn is_part_of_calculation(opcode: u8) -> bool {
    matches!(
        opcode,
        op::ILOAD..=op::ALOAD_3
            | op::IALOAD..=op::DALOAD
            | op::ICONST_0..=op::DCONST_1
            | op::LDC..=op::LDC2_W
            | op::INVOKEVIRTUAL..=op::INVOKEINTERFACE
    )
}

fn is_primitive(descriptor: &str) -> bool {
    matches!(descriptor, "B" | "C" | "D" | "F" | "I" | "J" | "S" | "Z")
}

fn is_boxed(descriptor: &str) -> bool {
    let name = descriptor.strip_prefix("Ljava/lang/").and_then(|name| name.strip_suffix(';'));
    name.is_some_and(|name| {
        matches!(
            name,
            "Integer" | "Float" | "Double" | "Long" | "Byte" | "Character" | "Short" | "Boolean"
        )
    })
}

pub fn report(variables: &mut SharedVariables, _: &Shared, bugs: &mut BugReporter) {
    let mut found = BugAccumulator::default();
    for change in std::mem::take(&mut variables.changes) {
        if variables.is_shared(&change) {
            found.add(change.bug, change.line, bugs);
        }
    }
    found.report(bugs);
}
