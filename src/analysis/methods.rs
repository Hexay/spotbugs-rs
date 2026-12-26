//! Ports of the method lookups in `ClassInfo` and `Hierarchy2`.

use std::rc::Rc;

use super::{Classes, MemberId};
use crate::classfile::{ClassFile, Member, MemberRef};

const ACC_STATIC: u16 = 0x0008;
/// `native` and varargs.
const POLYMORPHIC: u16 = 0x0100 | 0x0080;

/// The declaration of a method, whose class may be a supertype of the one asked for.
#[derive(Clone)]
pub struct FoundMethod {
    pub id: MemberId,
    pub class: Rc<ClassFile>,
    index: usize,
}

impl FoundMethod {
    pub(super) fn new(class: Rc<ClassFile>, index: usize) -> Self {
        let Member { name, descriptor, access, .. } = &class.methods[index];
        let method = MemberRef { class: &class.name, name, descriptor };
        Self { id: MemberId::declared(method, access & ACC_STATIC != 0), class, index }
    }

    /// The first method of `class` with that name, static or not.
    pub fn by_name(class: &Rc<ClassFile>, name: &str, descriptor: &str) -> Option<Self> {
        let is_match = |method: &Member| method.name == name && method.descriptor == descriptor;
        Some(Self::new(class.clone(), class.methods.iter().position(is_match)?))
    }

    pub fn member(&self) -> &Member {
        &self.class.methods[self.index]
    }
}

impl Classes<'_> {
    /// `Hierarchy2.findInvocationLeastUpperBound`: looks in superclasses, then in interfaces.
    /// Throws if the class itself is broken, but ignores broken supertypes.
    pub fn find_invoked_method(&self, method: MemberRef, is_static: bool) -> Option<FoundMethod> {
        self.find_declared_method(method, is_static).or_else(|| {
            let class = self.get(method.class).ok()?;
            let supertypes = class.superclass.iter().chain(&class.interfaces);
            supertypes.filter(|name| !self.is_broken(name)).find_map(|name| {
                self.find_invoked_method(MemberRef { class: name, ..method }, is_static)
            })
        })
    }

    /// `ClassInfo.findMethod`
    pub fn find_declared_method(&self, method: MemberRef, is_static: bool) -> Option<FoundMethod> {
        let class = self.get(method.class).ok()?;
        let index = class.methods.iter().position(|m| {
            m.name == method.name
                && (m.access & ACC_STATIC != 0) == is_static
                && (m.descriptor == method.descriptor || is_polymorphic(&class, m))
        })?;
        Some(FoundMethod { id: MemberId::declared(method, is_static), class, index })
    }

    /// `Hierarchy2.findSuperMethods`
    pub fn super_methods(&self, method: &MemberId) -> Vec<FoundMethod> {
        let mut found = Vec::new();
        self.add_super_methods(&method.class, method, &mut found);
        found.retain(|known| known.id != *method);
        found
    }

    fn add_super_methods(&self, class: &str, method: &MemberId, found: &mut Vec<FoundMethod>) {
        let Some(class_file) = self.problems.check(self.get(class)) else { return };
        let wanted = MemberRef { class, ..method.as_ref() };
        if let Some(own) = self.find_declared_method(wanted, method.is_static) {
            if found.iter().any(|known| known.id == own.id) {
                return;
            }
            found.push(own);
        }
        for supertype in class_file.superclass.iter().chain(&class_file.interfaces) {
            self.add_super_methods(supertype, method, found);
        }
    }
}

/// Whether the method can be called with any descriptor.
fn is_polymorphic(class: &ClassFile, method: &Member) -> bool {
    matches!(class.name.as_str(), "java/lang/invoke/MethodHandle" | "java/lang/invoke/VarHandle")
        && method.access & POLYMORPHIC == POLYMORPHIC
}
