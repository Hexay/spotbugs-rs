//! Ports of `ReflectiveAccessTracker`, `ReflectiveFieldAccessor` and `ReflectiveInvocation`: fields
//! used through a method handle, a variable handle or an atomic updater in a static field.

use std::collections::HashMap;
use std::rc::Rc;

use super::field_uses::FieldSet;
use crate::analysis::MemberId;
use crate::bugs::SourceLine;
use crate::java::JavaHashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    Get,
    Set,
    Both,
}

pub struct Accessor {
    pub field: Rc<MemberId>,
    pub access: Access,
    pub line: SourceLine,
    /// Where the handle must be stored for the accessor to count.
    pub stored_at: i32,
    was_used: bool,
}

/// A call on a handle. Method handles do not tell what they do with the field.
struct Invocation {
    handle: MemberId,
    access: Option<Access>,
}

#[derive(Default)]
pub struct ReflectiveAccesses {
    accessors: Vec<Accessor>,
    by_handle: HashMap<Rc<MemberId>, usize>,
    by_field: JavaHashMap<Rc<MemberId>, Vec<usize>>,
    invocations: Vec<Invocation>,
    read: FieldSet,
    pub written: FieldSet,
}

impl Access {
    fn reads(self) -> bool {
        self != Self::Set
    }

    fn writes(self) -> bool {
        self != Self::Get
    }
}

impl Accessor {
    pub fn new(field: Rc<MemberId>, access: Access, line: SourceLine, stored_at: i32) -> Self {
        Self { field, access, line, stored_at, was_used: false }
    }
}

impl ReflectiveAccesses {
    pub fn declare(&mut self, handle: Rc<MemberId>, accessor: Accessor) {
        let index = self.accessors.len();
        self.by_handle.entry(handle).or_insert(index);
        match self.by_field.get_mut(&accessor.field) {
            Some(accessors) => accessors.push(index),
            None => drop(self.by_field.insert(accessor.field.clone(), vec![index])),
        }
        self.accessors.push(accessor);
    }

    /// `class` is that of a handle on which `method` is called.
    pub fn invoke(&mut self, handle: MemberId, class: &str, method: &str) {
        let access = match class {
            "java/lang/invoke/MethodHandle" => {
                matches!(method, "invoke" | "invokeExact" | "invokeWithArguments").then_some(None)
            }
            "java/lang/invoke/VarHandle" => variable_handle_access(method).map(Some),
            _ => updater_access(method).map(Some),
        };
        if let Some(access) = access {
            self.invocations.push(Invocation { handle, access });
        }
    }

    pub fn resolve(&mut self) {
        for Invocation { handle, access } in &self.invocations {
            let Some(index) = self.by_handle.get(handle) else { continue };
            let accessor = &mut self.accessors[*index];
            accessor.was_used = true;
            let access = access.unwrap_or(accessor.access);
            if access.reads() {
                self.read.insert(accessor.field.clone());
            }
            if access.writes() {
                self.written.insert(accessor.field.clone());
            }
        }
    }

    /// With the line that declares the best accessor for writing.
    pub fn never_written(&self) -> Vec<(&Rc<MemberId>, &SourceLine)> {
        self.used_one_way(&self.read, &self.written, Access::Set)
    }

    /// With the line that declares the best accessor for reading.
    pub fn never_read(&self) -> Vec<(&Rc<MemberId>, &SourceLine)> {
        self.used_one_way(&self.written, &self.read, Access::Get)
    }

    fn used_one_way(
        &self,
        used: &FieldSet,
        unused: &FieldSet,
        missing: Access,
    ) -> Vec<(&Rc<MemberId>, &SourceLine)> {
        let fields = self.by_field.iter();
        let fields = fields.filter(|(field, _)| used.contains(*field) && !unused.contains(*field));
        let line = |accessors: &[usize]| {
            let mut all = accessors.iter().map(|index| &self.accessors[*index]);
            let first = all.clone().next().expect("a field in the map has an accessor");
            let fits = |a: &&Accessor| a.access == missing || a.access == Access::Both;
            &all.find(fits).unwrap_or(first).line
        };
        fields.map(|(field, accessors)| (field, line(accessors))).collect()
    }

    /// Fields with accessors that are never used, and the lines that declare those.
    pub fn unused_accessors(&self) -> JavaHashMap<Rc<MemberId>, Vec<&SourceLine>> {
        let mut lines: JavaHashMap<Rc<MemberId>, Vec<&SourceLine>> = JavaHashMap::new();
        for accessor in self.accessors.iter().filter(|accessor| !accessor.was_used) {
            match lines.get_mut(&accessor.field) {
                Some(lines) => lines.push(&accessor.line),
                None => drop(lines.insert(accessor.field.clone(), vec![&accessor.line])),
            }
        }
        lines
    }

    pub fn is_accessed(&self, field: &MemberId) -> bool {
        self.read.contains(field) || self.written.contains(field)
    }
}

/// `MethodHandles.Lookup` methods that find fields.
pub fn lookup_access(method: &str, descriptor: &str) -> Option<Access> {
    let (access, handle) = match method {
        "findGetter" | "findStaticGetter" => (Access::Get, "Ljava/lang/invoke/MethodHandle;"),
        "findSetter" | "findStaticSetter" => (Access::Set, "Ljava/lang/invoke/MethodHandle;"),
        "findVarHandle" | "findStaticVarHandle" => (Access::Both, "Ljava/lang/invoke/VarHandle;"),
        _ => return None,
    };
    descriptor.ends_with(handle).then_some(access)
}

fn variable_handle_access(method: &str) -> Option<Access> {
    Some(match method {
        "get" | "getVolatile" | "getAcquire" | "getOpaque" => Access::Get,
        "set" | "setVolatile" | "setRelease" | "setOpaque" => Access::Set,
        "compareAndSet"
        | "compareAndExchange"
        | "compareAndExchangeAcquire"
        | "compareAndExchangeRelease"
        | "weakCompareAndSetPlain"
        | "weakCompareAndSet"
        | "weakCompareAndSetAcquire"
        | "weakCompareAndSetRelease"
        | "getAndSet"
        | "getAndSetAcquire"
        | "getAndSetRelease"
        | "getAndAdd"
        | "getAndAddAcquire"
        | "getAndAddRelease"
        | "getAndBitwiseOr"
        | "getAndBitwiseOrRelease"
        | "getAndBitwiseOrAcquire"
        | "getAndBitwiseAnd"
        | "getAndBitwiseAndRelease"
        | "getAndBitwiseAndAcquire"
        | "getAndBitwiseXor"
        | "getAndBitwiseXorRelease"
        | "getAndBitwiseXorAcquire" => Access::Both,
        _ => return None,
    })
}

fn updater_access(method: &str) -> Option<Access> {
    Some(match method {
        "get" => Access::Get,
        "set" | "lazySet" => Access::Set,
        "compareAndSet" | "weakCompareAndSet" | "getAndSet" | "getAndIncrement"
        | "getAndDecrement" | "getAndAdd" | "incrementAndGet" | "decrementAndGet" | "addAndGet"
        | "getAndUpdate" | "updateAndGet" | "getAndAccumulate" | "accumulateAndGet" => Access::Both,
        _ => return None,
    })
}
