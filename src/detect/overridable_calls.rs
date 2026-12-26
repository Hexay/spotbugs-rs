//! Port of `FindOverridableMethodCall`: constructors, `clone` and `readObject` that call methods
//! which a subclass can override, directly or through others.

use std::collections::{HashMap, HashSet};

use super::context::{ClassContext, ACC_FINAL, ACC_PRIVATE};
use super::lambdas::{bootstrap_index, bootstrap_methods, bootstrap_target};
use super::method_context::MethodContext;
use crate::analysis::MemberId;
use crate::bugs::{
    BugAccumulator, BugInstance, BugReporter, MethodAnnotation, SourceLine, LOW_PRIORITY,
    NORMAL_PRIORITY,
};
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::classfile::{Member, MemberRef};
use crate::stack::{argument_count, At, OpcodeStack};

/// Methods that create or restore an object, by index: constructors, `clone` and `readObject`.
const KINDS: [(&str, i32); 3] = [
    ("MC_OVERRIDABLE_METHOD_CALL_IN_CONSTRUCTOR", LOW_PRIORITY),
    ("MC_OVERRIDABLE_METHOD_CALL_IN_CLONE", NORMAL_PRIORITY),
    ("MC_OVERRIDABLE_METHOD_CALL_IN_READ_OBJECT", NORMAL_PRIORITY),
];

/// A call in a method that creates an object.
#[derive(Clone)]
struct Origin {
    method: MemberId,
    line: SourceLine,
}

struct Called {
    id: MemberId,
    is_overridable: bool,
}

struct Calls<'a> {
    class: &'a ClassContext<'a>,
    found: BugAccumulator,
    /// By called method and kind.
    origins: [HashMap<MemberId, Origin>; 3],
    to_overridable: HashMap<MemberId, MemberId>,
    callees: HashMap<MemberId, Vec<MemberId>>,
    callers: HashMap<MemberId, Vec<MemberId>>,
    /// The same for lambdas and method references, by bootstrap method.
    dynamic_origins: [HashMap<u16, Origin>; 3],
    dynamic_callers: HashMap<u16, Vec<MemberId>>,
}

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    if class.class.access & ACC_FINAL != 0 {
        return Ok(());
    }
    let mut calls = Calls {
        class,
        found: BugAccumulator::default(),
        origins: Default::default(),
        to_overridable: HashMap::new(),
        callees: HashMap::new(),
        callers: HashMap::new(),
        dynamic_origins: Default::default(),
        dynamic_callers: HashMap::new(),
    };
    for method in class.methods_with_code() {
        let mut scan = method.stack_scan();
        while let Some(at) = scan.next()? {
            match at.opcode() {
                op::INVOKEDYNAMIC => calls.see_dynamic_call(&method, &at, &scan.stack),
                op::INVOKEVIRTUAL | op::INVOKEINTERFACE => {
                    calls.see_call(&method, &at, &scan.stack, bugs)?;
                }
                _ => {}
            }
        }
    }
    calls.resolve_dynamic_calls(bugs);
    calls.found.report_with_shared_lines(bugs);
    Ok(())
}

impl Calls<'_> {
    fn see_dynamic_call(&mut self, method: &MethodContext, at: &At, stack: &OpcodeStack) {
        let next_opcode = method.code.bytecode.get(at.instruction.next_pc());
        let bootstrap = bootstrap_index(self.class.class, at.instruction.index());
        let Some(bootstrap) = bootstrap.filter(|_| stack.depth() > 0) else { return };
        if next_opcode == Some(&op::PUTFIELD) {
            return;
        }
        let caller = own_method(self.class, method.method);
        match self.kind_of_caller(method, stack, 0) {
            Some(kind) => {
                let line = method.source_line_at(at.instruction.pc);
                self.dynamic_origins[kind].insert(bootstrap, Origin { method: caller, line });
            }
            None => self.dynamic_callers.entry(bootstrap).or_default().push(caller),
        }
    }

    fn see_call(
        &mut self,
        method: &MethodContext,
        at: &At,
        stack: &OpcodeStack,
        bugs: &mut BugReporter,
    ) -> Result<()> {
        let Some(found) = at.found_method().ok().flatten() else { return Ok(()) };
        let called = Called { is_overridable: is_overridable(found.member()), id: found.id };
        let reference = self.class.class.constants.member(at.instruction.index())?;
        let receiver = argument_count(reference.descriptor);
        let caller = own_method(self.class, method.method);
        if let Some(kind) = self.kind_of_caller(method, stack, receiver) {
            let line = method.source_line_at(at.instruction.pc);
            self.record_origin(kind, Origin { method: caller, line }, called, bugs);
        } else if stack.item(receiver).borrow().register == 0 && !is_overridable(method.method) {
            self.record_call(caller, called, bugs);
        }
        Ok(())
    }

    /// `visitBootstrapMethods`, after all methods.
    fn resolve_dynamic_calls(&mut self, bugs: &mut BugReporter) {
        for index in 0..bootstrap_methods(self.class.class).len() as u16 {
            let origins = [0, 1, 2].map(|kind| self.dynamic_origins[kind].remove(&index));
            let callers = self.dynamic_callers.remove(&index).unwrap_or_default();
            let Some(target) = bootstrap_target(self.class.class, index) else { continue };
            let called = || Called {
                id: own_method(self.class, target),
                is_overridable: is_overridable(target),
            };
            for (kind, origin) in origins.into_iter().enumerate() {
                if let Some(origin) = origin {
                    self.record_origin(kind, origin, called(), bugs);
                }
            }
            for caller in callers {
                self.record_call(caller, called(), bugs);
            }
        }
    }

    /// Whether a method that creates an object calls something on that object.
    fn kind_of_caller(
        &self,
        method: &MethodContext,
        stack: &OpcodeStack,
        receiver: usize,
    ) -> Option<usize> {
        let Member { name, descriptor, .. } = method.method;
        let receiver = stack.item(receiver);
        let receiver = receiver.borrow();
        let is_clone = || {
            let returned = descriptor.strip_prefix("()L").and_then(|d| d.strip_suffix(';'));
            returned.is_some_and(|r| r == self.class.class.name || r == "java/lang/Object")
                && receiver.returned_by().is_some_and(|m| Some(m) == self.super_clone().as_ref())
        };
        match name.as_str() {
            "<init>" if receiver.register == 0 => Some(0),
            "clone" if is_clone() => Some(1),
            "readObject" if descriptor == "(Ljava/io/ObjectInputStream;)V" => Some(2),
            _ => None,
        }
    }

    fn super_clone(&self) -> Option<MemberId> {
        let superclass = self.class.class.superclass.as_deref()?;
        let classes = &self.class.shared.classes;
        if classes.get(superclass).is_err() {
            classes.problems.log(format!("Could not find XClass object for {superclass}."));
            return None;
        }
        let own_type = format!("()L{superclass};");
        let find = |descriptor: &str| {
            let clone = MemberRef { class: superclass, name: "clone", descriptor };
            Some(classes.find_declared_method(clone, false)?.id)
        };
        find(&own_type).or_else(|| find("()Ljava/lang/Object;"))
    }

    /// `checkAndRecordDirectCase`, then `checkAndRecordCallFrom...`
    fn record_origin(
        &mut self,
        kind: usize,
        origin: Origin,
        called: Called,
        bugs: &mut BugReporter,
    ) {
        let overridable = match called.is_overridable && self.is_own(&called.id) {
            true => Some(called.id.clone()),
            false => {
                let known = self.overridable_callee(&called.id, &mut HashSet::new());
                known.filter(|overridable| self.is_own(overridable))
            }
        };
        match overridable {
            Some(overridable) => {
                let (pattern, priority) = KINDS[kind];
                let mut bug = self.class.bug(pattern, priority);
                bug.annotations.extend([
                    self.class.known_method(&origin.method, MethodAnnotation::DEFAULT_ROLE),
                    self.class.known_method(&overridable, MethodAnnotation::CALLED_ROLE),
                ]);
                self.found.add(bug, origin.line, bugs);
            }
            None => {
                self.origins[kind].insert(called.id, origin);
            }
        }
    }

    /// A call from a method that cannot be overridden itself.
    fn record_call(&mut self, caller: MemberId, called: Called, bugs: &mut BugReporter) {
        let origins = [0, 1, 2].map(|kind| self.origin_of(kind, &caller, &mut HashSet::new()));
        let has_origin = origins.iter().any(Option::is_some);
        if called.is_overridable {
            if self.is_own(&called.id) && has_origin {
                self.report_indirect(origins, &called.id, bugs);
            } else {
                self.to_overridable.insert(caller, called.id);
            }
            return;
        }
        if has_origin {
            let overridable = self.overridable_callee(&called.id, &mut HashSet::new());
            if let Some(overridable) = overridable {
                if self.is_own(&overridable) {
                    self.report_indirect(origins, &overridable, bugs);
                }
                return;
            }
        }
        self.callees.entry(caller.clone()).or_default().push(called.id.clone());
        self.callers.entry(called.id).or_default().push(caller);
    }

    fn report_indirect(
        &mut self,
        origins: [Option<Origin>; 3],
        overridable: &MemberId,
        bugs: &mut BugReporter,
    ) {
        for (origin, (pattern, priority)) in origins.into_iter().zip(KINDS) {
            let Some(origin) = origin else { continue };
            let Some(method) = origin.method.find_in(&self.class.class.methods) else { continue };
            let mut bug = BugInstance::new(pattern, priority);
            self.class.add_class_and_method(method, &mut bug);
            let role = MethodAnnotation::CALLED_ROLE;
            bug.annotations.push(self.class.known_method(overridable, role));
            self.found.add(bug, origin.line, bugs);
        }
    }

    fn overridable_callee(
        &self,
        caller: &MemberId,
        visited: &mut HashSet<MemberId>,
    ) -> Option<MemberId> {
        if let Some(overridable) = self.to_overridable.get(caller) {
            return Some(overridable.clone());
        }
        let callees = self.callees.get(caller)?;
        callees.iter().find_map(|callee| {
            let is_new = visited.insert(callee.clone());
            is_new.then(|| self.overridable_callee(callee, visited)).flatten()
        })
    }

    fn origin_of(
        &self,
        kind: usize,
        callee: &MemberId,
        visited: &mut HashSet<MemberId>,
    ) -> Option<Origin> {
        if let Some(origin) = self.origins[kind].get(callee) {
            return Some(origin.clone());
        }
        let callers = self.callers.get(callee)?;
        callers.iter().find_map(|caller| {
            let is_new = visited.insert(caller.clone());
            is_new.then(|| self.origin_of(kind, caller, visited)).flatten()
        })
    }

    fn is_own(&self, method: &MemberId) -> bool {
        self.class.shared.classes.is_subtype(&self.class.class.name, &method.class)
    }
}

fn own_method(class: &ClassContext, method: &Member) -> MemberId {
    MemberId::of_member(&class.class.name, method)
}

fn is_overridable(method: &Member) -> bool {
    method.access & (ACC_PRIVATE | ACC_FINAL) == 0
}
