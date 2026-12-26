//! Which methods others can call, and which fields belong to the class.

use std::rc::Rc;

use crate::analysis::{enclosing_class, inner_class_flags, MemberId};
use crate::classfile::reader::Result;
use crate::classfile::{Attribute, ClassFile, Member};
use crate::detect::context::{ClassContext, ACC_PUBLIC, ACC_STATIC};
use crate::detect::nests::nest_hosts;
use crate::stack::ItemRef;

/// Whether a field is not public and in the class, a superclass or a public class around it.
pub fn is_own_private(class: &ClassContext, field: &MemberId) -> bool {
    let shared = class.shared;
    let members = &shared.stack.members;
    let found = members.field_with_access(&shared.classes, field.as_ref(), field.is_static);
    if found.access & ACC_PUBLIC != 0 {
        return false;
    }
    let get = |name: &str| shared.classes.problems.check(shared.classes.get(name));
    let mut outer = Some(class.class.name.clone());
    let mut is_inner = false;
    while let Some(name) = outer {
        let Some(current) = get(&name) else { return false };
        if is_inner && !is_public(&current) {
            return false;
        }
        is_inner = true;
        let mut superclass = Some(name);
        while let Some(name) = superclass {
            if name == field.class {
                return true;
            }
            let Some(class) = get(&name) else { return false };
            superclass = class.superclass.clone();
        }
        outer = enclosing_class(&current).cloned();
    }
    false
}

/// `XClass.isPublic`
fn is_public(class: &ClassFile) -> bool {
    inner_class_flags(class).unwrap_or(class.access) & ACC_PUBLIC != 0
}

/// `overridesMethodFromPublicSupertype`
pub fn overrides_public(class: &ClassContext, method: &Member) -> bool {
    if method.access & ACC_STATIC != 0 {
        return false;
    }
    let method = MemberId::of_member(&class.class.name, method);
    let overridden = class.shared.classes.super_methods(&method);
    overridden.iter().any(|method| is_public(&method.class))
}

/// Whether it is `this` or the object of an outer class.
pub fn is_own_object(class: &ClassContext, target: &ItemRef) -> Result<bool> {
    let target = target.borrow();
    if target.register == 0 {
        return Ok(true);
    }
    let outer = target.field().filter(|field| field.name.starts_with("this$"));
    let is_nested = class.class.attributes.iter().any(|attribute| match attribute {
        Attribute::InnerClasses(entries) => entries.iter().any(|e| e.inner == class.class.name),
        _ => false,
    });
    let Some(outer) = outer.filter(|_| is_nested) else { return Ok(false) };
    let is_outer = |host: &Rc<ClassFile>| outer.descriptor == format!("L{};", host.name);
    // TODO: log the exception for a missing host.
    Ok(nest_hosts(class)?.is_ok_and(|hosts| hosts.iter().any(is_outer)))
}
