//! Port of `ResourceInMultipleThreadsDetector`: fields used in several methods that threads run.

use std::collections::{HashMap, HashSet};

use super::context::{ClassContext, ACC_STATIC, ACC_SYNCHRONIZED};
use super::finally_duplicates::FinallyDuplicates;
use super::lambdas::{bootstrap_index, bootstrap_target};
use super::method_context::{MethodContext, MethodKey};
use super::multithreaded::is_synchronized_collection;
use super::mutable_classes::has_setter_name;
use crate::analysis::MemberId;
use crate::bugs::{BugInstance, BugReporter, LOW_PRIORITY};
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::classfile::{ClassFile, Member, MemberRef};
use crate::java::JavaHashMap;
use crate::stack::{At, OpcodeStack};

#[derive(Default)]
struct ThreadMethods {
    calls: HashMap<MemberId, HashSet<MemberId>>,
    /// What threads run and the methods that those call.
    used: HashSet<MemberId>,
}

struct FieldUse {
    is_modified: bool,
    is_always_synchronized: bool,
    is_only_assigned: bool,
    bugs: JavaHashMap<MethodKey, BugSet>,
}

type BugSet = JavaHashMap<BugInstance, ()>;

/// The table of the uses is as old as the detector, because their order depends on its capacity.
#[derive(Default)]
pub struct Fields {
    synchronized_collections: HashSet<MemberId>,
    uses: JavaHashMap<MemberId, FieldUse>,
}

pub fn visit(fields: &mut Fields, class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    let mut threads = ThreadMethods::default();
    for method in class.methods_with_code() {
        let caller = own_method(class.class, method.method);
        let mut scan = method.stack_scan();
        while let Some(at) = scan.next()? {
            threads.note_call(&caller, &at, &scan.stack);
        }
    }
    fields.synchronized_collections.clear();
    fields.uses.clear();
    for method in class.methods_with_code() {
        if threads.used.contains(&own_method(class.class, method.method)) {
            fields.collect_uses(&method)?;
        }
    }

    let mut found = BugSet::new();
    for (_, field_use) in fields.uses.iter().filter(|(_, field_use)| field_use.is_unsafe()) {
        for bug in field_use.bugs.iter().flat_map(|(_, bugs)| bugs.keys()) {
            found.insert(bug.clone(), ());
        }
    }
    found.keys().for_each(|bug| bugs.report(bug.clone()));
    Ok(())
}

fn own_method(class: &ClassFile, method: &Member) -> MemberId {
    let id =
        MemberRef { class: &class.name, name: &method.name, descriptor: &method.descriptor };
    MemberId::declared(id, method.access & ACC_STATIC != 0)
}

impl ThreadMethods {
    fn note_call(&mut self, caller: &MemberId, at: &At, stack: &OpcodeStack) {
        let class = at.subject.class;
        let (called, is_used) = match at.opcode() {
            op::INVOKEDYNAMIC => {
                let bootstrap = bootstrap_index(class, at.instruction.index());
                let Some(lambda) = bootstrap.and_then(|index| bootstrap_target(class, index)) else {
                    return;
                };
                let is_used = stack.depth() > 1
                    && *stack.item(1).borrow().signature == *"Ljava/lang/Thread;"
                    && !uses_runtime(stack);
                (own_method(class, lambda), is_used)
            }
            op::INVOKEVIRTUAL..=op::INVOKEINTERFACE => {
                let Some(called) = at.found_method().ok().flatten() else { return };
                let is_used = self.used.contains(caller) && called.id.class == class.name;
                (called.id, is_used)
            }
            _ => return,
        };
        self.calls.entry(caller.clone()).or_default().insert(called.clone());
        if is_used {
            self.used.extend(self.calls.get(&called).into_iter().flatten().cloned());
            self.used.insert(called);
        }
    }
}

/// Threads made for a shutdown hook do not count.
fn uses_runtime(stack: &OpcodeStack) -> bool {
    (0..stack.depth()).any(|offset| {
        let item = stack.item(offset);
        let item = item.borrow();
        item.returned_by().is_some_and(|method| method.class == "java/lang/Runtime")
    })
}

impl Fields {
    fn collect_uses(&mut self, method: &MethodContext) -> Result<()> {
        let is_initializer = method.method.name.starts_with('<');
        let copies = FinallyDuplicates::find(method.code)?;
        let mut is_synchronized = method.method.access & ACC_SYNCHRONIZED != 0;
        let mut scan = method.stack_scan();
        while let Some(at) = scan.next()? {
            let stack = &scan.stack;
            let opcode = at.opcode();
            is_synchronized = opcode == op::MONITORENTER
                || is_synchronized && opcode != op::MONITOREXIT;
            let is_assignment = matches!(opcode, op::PUTFIELD | op::PUTSTATIC);
            let is_call = matches!(opcode, op::INVOKEVIRTUAL..=op::INVOKEINTERFACE);
            if !(is_assignment || is_call)
                || stack.depth() == 0
                || copies.has_earlier_copy(at.instruction.pc)
            {
                continue;
            }
            let (field, is_modified) = if is_assignment {
                let Some(field) = at.found_field().ok().flatten() else { continue };
                if makes_synchronized_collection(stack) {
                    self.synchronized_collections.insert((*field.id).clone());
                    continue;
                }
                if is_initializer {
                    continue;
                }
                ((*field.id).clone(), true)
            } else {
                let Some(called) = at.found_method().ok().flatten() else { continue };
                let first = stack.item(stack.depth() - 1);
                let Some(field) = first.borrow().field().cloned() else { continue };
                (field, has_setter_name(&called.id.name))
            };
            if field.descriptor.contains("java/util/concurrent/atomic")
                || self.synchronized_collections.contains(&field)
            {
                continue;
            }
            let bug = describe(method, &at, stack, &field, is_call)?;
            let field_use = self.uses.compute_if_absent(field, FieldUse::new);
            field_use.is_modified |= is_modified;
            field_use.is_always_synchronized &= is_synchronized;
            field_use.is_only_assigned &= is_assignment;
            let of_method = field_use.bugs.compute_if_absent(method.method.into(), BugSet::new);
            of_method.insert(bug, ());
        }
        Ok(())
    }
}

impl FieldUse {
    fn new() -> Self {
        Self {
            is_modified: false,
            is_always_synchronized: true,
            is_only_assigned: true,
            bugs: JavaHashMap::new(),
        }
    }

    fn is_unsafe(&self) -> bool {
        self.is_modified
            && !self.is_always_synchronized
            && !self.is_only_assigned
            && self.bugs.len() > 1
    }
}

fn makes_synchronized_collection(stack: &OpcodeStack) -> bool {
    let value = stack.item(0);
    let value = value.borrow();
    value.returned_by().is_some_and(|method| is_synchronized_collection(method.as_ref()))
}

fn describe(
    method: &MethodContext,
    at: &At,
    stack: &OpcodeStack,
    field: &MemberId,
    is_call: bool,
) -> Result<BugInstance> {
    let kind = "AT_UNSAFE_RESOURCE_ACCESS_IN_THREAD";
    let mut bug = method.bug_at(kind, LOW_PRIORITY, at.instruction.pc);
    bug.annotations.push(method.class.known_field(field));
    if is_call {
        bug.annotations.push(method.called_method(at, stack)?);
    }
    Ok(bug)
}
