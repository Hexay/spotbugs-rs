//! What the superclasses do with a field.

use std::rc::Rc;

use super::backing::is_overridden;
use super::reachable::{find, with_access};
use super::{is_initializer, Id, Methods};
use crate::analysis::MemberId;
use crate::classfile::instructions::op;
use crate::classfile::ClassFile;
use crate::detect::context::{ClassContext, ACC_PUBLIC};
use crate::detect::method_context::MethodContext;
use crate::fast_hash::FastMap;

/// By class: its methods with the fields that they use as locks. Most classes of a program share a
/// few superclasses.
#[derive(Default)]
pub struct KnownLocks(FastMap<String, Vec<(Id, Vec<MemberId>)>>);

/// `findExposureInHierarchy`: inherited methods that change or return the field.
pub fn exposing_methods(class: &ClassContext, field: &MemberId) -> Methods {
    let is_public = with_access(class.shared, field).access & ACC_PUBLIC != 0;
    let is_wanted = |method: &MethodContext| {
        let uses = || find(method, &[op::PUTFIELD, op::PUTSTATIC, op::ARETURN]).into_iter();
        !is_overridden(class, method)
            && uses().any(|used| match used.opcode {
                op::ARETURN => used.top.is_some_and(|top| top.field() == Some(field)),
                _ => used.field.is_some_and(|stored| *stored == *field),
            })
            && !is_public
    };
    let mut found = Methods::new();
    for superclass in superclasses(class) {
        let context = ClassContext::new(&superclass, class.shared);
        for method in inheritable_methods(&context).filter(is_wanted) {
            found.insert(id_of(&method), ());
        }
    }
    found
}

/// `findLockUsageInHierarchy`: methods of superclasses that use the field as a lock.
pub fn locking_methods(class: &ClassContext, field: &MemberId, known: &mut KnownLocks) -> Methods {
    let mut found = Methods::new();
    for superclass in superclasses(class) {
        if !known.0.contains_key(&superclass.name) {
            let context = ClassContext::new(&superclass, class.shared);
            let locks = inheritable_methods(&context).map(|m| (id_of(&m), locks_of(&m)));
            let locks = locks.filter(|(_, locks)| !locks.is_empty()).collect();
            known.0.insert(superclass.name.clone(), locks);
        }
        for (method, locks) in &known.0[&superclass.name] {
            if locks.contains(field) {
                found.insert(method.clone(), ());
            }
        }
    }
    found
}

fn locks_of(method: &MethodContext) -> Vec<MemberId> {
    let locks = find(method, &[op::MONITORENTER]).into_iter();
    locks.filter_map(|lock| lock.top?.field().cloned()).collect()
}

fn superclasses(class: &ClassContext) -> Vec<Rc<ClassFile>> {
    let classes = &class.shared.classes;
    classes.problems.check(classes.superclasses(class.class)).unwrap_or_default()
}

fn inheritable_methods<'a>(class: &'a ClassContext<'a>) -> impl Iterator<Item = MethodContext<'a>> {
    class.methods_with_code().filter(|method| !is_initializer(&method.method.name))
}

fn id_of(method: &MethodContext) -> Id {
    Rc::new(MemberId::of_member(&method.class.class.name, method.method))
}
