//! Port of `FindImproperSynchronization`.

mod backing;
mod hierarchy;
mod reachable;
mod report;

use std::collections::HashSet;
use std::rc::Rc;

use super::context::{
    ClassContext, ACC_FINAL, ACC_PRIVATE, ACC_PROTECTED, ACC_PUBLIC, ACC_STATIC, ACC_SYNCHRONIZED,
};
use super::method_context::MethodContext;
use crate::analysis::MemberId;
use crate::bugs::{BugReporter, SourceLine, NORMAL_PRIORITY};
use crate::classfile::descriptor::return_type;
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::classfile::Member;
use crate::java::JavaHashMap;
use crate::stack::{At, OpcodeStack};
use backing::{is_collection, Backing};
use hierarchy::KnownLocks;
use reachable::with_access;

type Id = Rc<MemberId>;
/// Messages show the order of methods with the same name.
type Methods = JavaHashMap<Id, ()>;
type MethodsByField = JavaHashMap<Id, Methods>;
type Uses = JavaHashMap<Id, Vec<(Id, SourceLine)>>;

/// What the methods of a class do with fields and locks. A field is inherited if it belongs to
/// another class; the original thinks so of all fields of a member class. The original reuses the
/// tables for all classes, which shows in their order.
#[derive(Default)]
pub struct Findings {
    /// The methods through which other classes get an object.
    exposing_methods: Methods,
    synchronized_methods: Methods,
    /// The last method that uses each lock.
    declared_locks: JavaHashMap<Id, Id>,
    inherited_locks: JavaHashMap<Id, Id>,
    accessors: MethodsByField,
    inherited_accessors: MethodsByField,
    inherited_lock_users: MethodsByField,
    exposing_inherited: MethodsByField,
    users_of_open_locks: MethodsByField,
    users_of_inheritable_locks: MethodsByField,
    backing: Backing,
    open_collections: HashSet<Id>,
    inheritable_collections: HashSet<Id>,
    declared_collection_locks: Uses,
    inherited_collection_locks: Uses,
    collection_accessors: MethodsByField,
    inherited_collection_accessors: MethodsByField,
    known_locks: KnownLocks,
}

pub fn visit(findings: &mut Findings, class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    for field in &class.class.fields {
        findings.visit_field(class, field);
    }
    for method in &class.class.methods {
        let code = class.method_with_code(method);
        if class.is_user_generated_method(method) {
            if let Some(method) = &code {
                findings.backing.note_assignments(method, None);
            }
            let id = Rc::new(MemberId::of_member(&class.class.name, method));
            if !is_initializer(&method.name) {
                findings.visit_method(class, method, &id, bugs);
                if exposes_object(class, method) {
                    findings.exposing_methods.insert(id, ());
                }
            }
        }
        if let Some(method) = code {
            let mut scan = method.stack_scan();
            while let Some(at) = scan.next()? {
                findings.visit_instruction(&method, &at, &scan.stack);
            }
        }
    }
    report::report(findings, class, bugs);
    findings.clear();
    Ok(())
}

impl Findings {
    /// `clearState`
    fn clear(&mut self) {
        self.exposing_methods.clear();
        self.synchronized_methods.clear();
        self.declared_locks.clear();
        self.inherited_locks.clear();
        self.accessors.clear();
        self.inherited_accessors.clear();
        self.inherited_lock_users.clear();
        self.exposing_inherited.clear();
        self.users_of_open_locks.clear();
        self.users_of_inheritable_locks.clear();
        self.backing.clear();
        self.open_collections.clear();
        self.inheritable_collections.clear();
        self.declared_collection_locks.clear();
        self.inherited_collection_locks.clear();
        self.collection_accessors.clear();
        self.inherited_collection_accessors.clear();
    }

    fn visit_field(&mut self, class: &ClassContext, field: &Member) {
        let id = Rc::new(MemberId::of_member(&class.class.name, field));
        if !class.is_user_generated_field(field) || !is_collection(class.shared, &id) {
            return;
        }
        let access = field.access;
        if !is_inherited(class, &id) {
            if access & ACC_PUBLIC != 0 {
                self.open_collections.insert(id);
            } else if is_inheritable(class, access) {
                self.inheritable_collections.insert(id);
            }
            return;
        }
        if access & ACC_PRIVATE == 0 {
            self.open_collections.insert(id.clone());
        }
        let exposing = hierarchy::exposing_methods(class, &id);
        add_all(&mut self.inherited_collection_accessors, &id, &exposing);
    }

    fn visit_method(
        &mut self,
        class: &ClassContext,
        method: &Member,
        id: &Id,
        bugs: &mut BugReporter,
    ) {
        let has = |flags| method.access & flags == flags;
        if has(ACC_PUBLIC | ACC_SYNCHRONIZED) {
            if has(ACC_STATIC) {
                let kind = "USO_UNSAFE_STATIC_METHOD_SYNCHRONIZATION";
                let mut bug = crate::bugs::BugInstance::new(kind, NORMAL_PRIORITY);
                class.add_class_and_method(method, &mut bug);
                bugs.report(bug);
            }
            self.synchronized_methods.insert(id.clone(), ());
        }
    }

    fn visit_instruction(&mut self, method: &MethodContext, at: &At, stack: &OpcodeStack) {
        let class = method.class;
        let id = Rc::new(MemberId::of_member(&class.class.name, method.method));
        let top = || {
            let top = (stack.depth() > 0).then(|| stack.item(0))?;
            let field = top.borrow().field().cloned();
            field.map(Rc::new)
        };
        match at.opcode() {
            op::MONITORENTER => {
                if let Some(lock) = top() {
                    self.visit_lock(method, id, lock, method.source_line_at(at.instruction.pc));
                }
            }
            op::PUTSTATIC | op::PUTFIELD if !is_initializer(&method.method.name) => {
                let Some(field) = at.found_field().ok().flatten() else { return };
                self.note_exposure(class, &field.id, &id);
                if method.method.access & (ACC_PUBLIC | ACC_PROTECTED) == 0 {
                    return;
                }
                if is_collection(class.shared, &field.id) {
                    add(&mut self.collection_accessors, &field.id, &id);
                }
                if field.access & ACC_PUBLIC == 0 && !gives_new_lock_away(method, at, stack) {
                    add(&mut self.accessors, &field.id, &id);
                }
            }
            op::ARETURN => {
                let Some(field) = top() else { return };
                self.note_exposure(class, &field, &id);
                if is_collection(class.shared, &field) {
                    add(&mut self.collection_accessors, &field, &id);
                }
                if with_access(class.shared, &field).access & ACC_PUBLIC == 0 {
                    add(&mut self.accessors, &field, &id);
                }
            }
            _ => {}
        }
    }

    fn visit_lock(&mut self, method: &MethodContext, id: Id, lock: Id, line: SourceLine) {
        let class = method.class;
        let access = with_access(class.shared, &lock).access;
        let is_collection = is_collection(class.shared, &lock);
        if is_inherited(class, &lock) {
            self.inherited_locks.insert(lock.clone(), id.clone());
            if is_collection {
                let uses = self.inherited_collection_locks.get_or_put_default(lock.clone());
                uses.push((id.clone(), line));
                self.backing.note_inherited_assignments(class, &lock);
            }
            let exposing = hierarchy::exposing_methods(class, &lock);
            add_all(&mut self.inherited_accessors, &lock, &exposing);
            if access & ACC_PRIVATE == 0 {
                add(&mut self.users_of_open_locks, &lock, &id);
            }
            return;
        }
        self.declared_locks.insert(lock.clone(), id.clone());
        if is_collection {
            let uses = self.declared_collection_locks.get_or_put_default(lock.clone());
            uses.push((id.clone(), line));
        }
        if access & ACC_PUBLIC != 0 {
            add(&mut self.users_of_open_locks, &lock, &id);
        }
        if is_inheritable(class, access) {
            add(&mut self.users_of_inheritable_locks, &lock, &id);
        }
    }

    /// `checkLockUsageInHierarchy`, which only looks at the first method for each field.
    fn note_exposure(&mut self, class: &ClassContext, field: &Id, method: &Id) {
        if is_inherited(class, field) && !self.exposing_inherited.contains_key(field) {
            let users = hierarchy::locking_methods(class, field, &mut self.known_locks);
            add_all(&mut self.inherited_lock_users, field, &users);
            add(&mut self.exposing_inherited, field, method);
        }
    }
}

fn add(methods: &mut MethodsByField, field: &Id, method: &Id) {
    methods.get_or_put_default(field.clone()).insert(method.clone(), ());
}

fn add_all(methods: &mut MethodsByField, field: &Id, added: &Methods) {
    added.keys().for_each(|method| add(methods, field, method));
}

fn is_initializer(name: &str) -> bool {
    matches!(name, "<init>" | "<clinit>")
}

fn is_inherited(class: &ClassContext, field: &MemberId) -> bool {
    field.class.split('$').next() != Some(&class.class.name)
}

/// Whether classes can use the field that cannot use all fields.
fn is_inheritable(class: &ClassContext, access: u16) -> bool {
    match access & (ACC_PUBLIC | ACC_PROTECTED | ACC_PRIVATE) {
        0 => true,
        ACC_PROTECTED => class.class.access & ACC_FINAL == 0,
        _ => false,
    }
}

/// `isNewLockAssignedToCloneCopy` and `isNewLockAssignedToNewObject`
fn gives_new_lock_away(method: &MethodContext, at: &At, stack: &OpcodeStack) -> bool {
    if at.opcode() != op::PUTFIELD || stack.depth() < 2 {
        return false;
    }
    let (value, target) = (stack.item(0), stack.item(1));
    let (value, target) = (value.borrow(), target.borrow());
    let is_clone = method.method.name == "clone" && method.method.access & ACC_STATIC == 0;
    target.is_newly_allocated()
        || is_clone && value.is_newly_allocated() && target.register != 0
}

/// Whether others get objects of the class from the method.
fn exposes_object(class: &ClassContext, method: &Member) -> bool {
    let name = &class.class.name;
    let is_replacement = (&*method.name, &*method.descriptor)
        == ("readResolve", "()Ljava/lang/Object;")
        && class.shared.classes.is_subtype(name, "java/io/Serializable");
    if method.access & (ACC_STATIC | ACC_PUBLIC) == 0 || is_replacement {
        return false;
    }
    let own_type = format!("L{name};");
    if return_type(&method.descriptor) == own_type {
        return method.name != "clone";
    }
    let returned = method.source_signature().map(return_type).unwrap_or_default();
    let parameters = returned.strip_suffix(">;").and_then(|start| start.split_once('<'));
    // The original takes the class name for a regular expression, in which `$` never matches.
    parameters.is_some_and(|(_, parameters)| {
        !name.contains('$') && parameters.contains(&own_type)
    })
}
