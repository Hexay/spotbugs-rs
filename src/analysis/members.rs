//! Port of the lookups in `XFactory`: which declaration a field or method reference means.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::fmt;
use std::rc::Rc;

use super::member_key::{MemberKey, Wanted};
use super::{accessed_member, Accessed, Classes, FoundField};
use crate::classfile::descriptor::argument_types;
use crate::classfile::{is_synthetic, ClassFile, Member, MemberRef};
use crate::fast_hash::{FastMap, FastSet};
use crate::java::{hash_all, string_hash, JavaHash, JavaHashMap};

const ACC_STATIC: u16 = 0x0008;
const ACC_SYNTHETIC: u16 = 0x1000;

/// A field or method, with the slashed name of the class that declares it if that is known.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MemberId {
    pub class: String,
    pub name: String,
    pub descriptor: String,
    pub is_static: bool,
    /// In the original a resolved and an unresolved member are never equal.
    pub is_resolved: bool,
}

/// The hash codes of `FieldOrMethodDescriptor` and, for unresolved members, `AbstractClassMember`.
impl JavaHash for MemberId {
    fn java_hash(&self) -> i32 {
        let [name, descriptor] = [&self.name, &self.descriptor].map(|text| string_hash(text));
        if !self.is_resolved {
            return string_hash(&self.class.replace('/', ".")) ^ name ^ descriptor;
        }
        let is_static = if self.is_static { 1231 } else { 1237 };
        hash_all(&[string_hash(&self.class), hash_all(&[name, descriptor]), is_static])
    }
}

/// `FieldOrMethodDescriptor.toString`
impl fmt::Display for MemberId {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let modifier = if self.is_static { "static " } else { "" };
        write!(f, "{modifier}{}.{}{}", self.class.replace('/', "."), self.name, self.descriptor)
    }
}

type Resolved = RefCell<FastMap<MemberId, Rc<MemberId>>>;

/// References that cannot be resolved are remembered, and later lookups through subclasses stop at
/// them. The order of the lookups therefore matters, as in the original.
#[derive(Default)]
pub struct Members {
    /// Classes whose declarations are known to the factory. Others can be parsed but never match.
    interned: FastSet<String>,
    fields: Resolved,
    methods: Resolved,
    /// Methods that were not found, in the order in which they were looked up.
    unresolved: RefCell<Vec<Rc<MemberId>>>,
    /// Whether there is an `ObligationPolicyDatabase`, for which the parameters of methods that are
    /// not found get looked up.
    pub has_obligations: Cell<bool>,
}

/// The modifiers as ASM has them, which knows no difference between the ways to be synthetic.
pub(super) fn field_access(field: &Member) -> u16 {
    if is_synthetic(field) { field.access | ACC_SYNTHETIC } else { field.access }
}

impl MemberId {
    pub fn unresolved(member: MemberRef, is_static: bool) -> Self {
        Self {
            class: member.class.to_owned(),
            name: member.name.to_owned(),
            descriptor: member.descriptor.to_owned(),
            is_static,
            is_resolved: false,
        }
    }

    /// For a member that its class is known to declare.
    pub fn declared(member: MemberRef, is_static: bool) -> Self {
        Self { is_resolved: true, ..Self::unresolved(member, is_static) }
    }

    /// `class` declares `member`.
    pub fn of_member(class: &str, member: &Member) -> Self {
        let Member { name, descriptor, access, .. } = member;
        Self::declared(MemberRef { class, name, descriptor }, access & ACC_STATIC != 0)
    }

    pub fn as_ref(&self) -> MemberRef<'_> {
        MemberRef { class: &self.class, name: &self.name, descriptor: &self.descriptor }
    }

    fn in_class(&self, class: &str) -> Self {
        Self { class: class.to_owned(), ..self.clone() }
    }

    pub fn find_in<'m>(&self, members: &'m [Member]) -> Option<&'m Member> {
        members.iter().find(|m| {
            m.name == self.name
                && m.descriptor == self.descriptor
                && (m.access & ACC_STATIC != 0) == self.is_static
        })
    }
}

/// The answer of an earlier lookup.
fn known(members: &Resolved, member: MemberRef, is_static: bool) -> Option<Rc<MemberId>> {
    members.borrow().get(&Wanted { member, is_static } as &dyn MemberKey).cloned()
}

/// Takes a broken class for a missing one.
fn silent(classes: &Classes, name: &str) -> Option<Rc<ClassFile>> {
    if classes.is_broken(name) { None } else { classes.get(name).ok() }
}

impl Members {
    pub fn new(interned: impl IntoIterator<Item = String>) -> Self {
        Self { interned: interned.into_iter().collect(), ..Self::default() }
    }

    /// `XFactory.createXField`
    pub fn field(&self, classes: &Classes, field: MemberRef, is_static: bool) -> Rc<MemberId> {
        if let Some(known) = known(&self.fields, field, is_static) {
            return known;
        }
        let wanted = MemberId::unresolved(field, is_static);
        let parents = |class: &ClassFile| {
            let interfaces = class.interfaces.iter().filter(|_| is_static);
            class.superclass.iter().chain(interfaces).cloned().collect()
        };
        let class_of = |name: &str| classes.problems.check(classes.get(name));
        self.resolve(&self.fields, wanted, class_of, |class| &class.fields, parents)
    }

    /// `XFactory.getExactXField`, which looks into other classes only if an earlier lookup did.
    pub fn exact_field(
        &self,
        classes: &Classes,
        field: MemberRef,
        is_static: bool,
    ) -> Rc<MemberId> {
        if let Some(known) = known(&self.fields, field, is_static) {
            return known;
        }
        let wanted = MemberId::unresolved(field, is_static);
        let class =
            silent(classes, field.class).filter(|_| self.interned.contains(field.class));
        let is_resolved = class.is_some_and(|class| wanted.find_in(&class.fields).is_some());
        Rc::new(MemberId { is_resolved, ..wanted })
    }

    /// `field` with its modifiers. A field that is not found has none but `static`.
    pub fn field_with_access(
        &self,
        classes: &Classes,
        field: MemberRef,
        is_static: bool,
    ) -> FoundField {
        let id = self.field(classes, field, is_static);
        let class = silent(classes, &id.class).filter(|_| id.is_resolved);
        let declared = class.as_ref().and_then(|class| id.find_in(&class.fields));
        let access = declared.map_or(if is_static { ACC_STATIC } else { 0 }, field_access);
        FoundField { id, access }
    }

    /// `XFactory.allFields`, in the order of the original. `classes_in_order` are all classes of
    /// the program with those they refer to.
    pub fn all_fields(&self, classes: &Classes, classes_in_order: &[String]) -> Vec<Rc<MemberId>> {
        let mut all = JavaHashMap::new();
        for name in classes_in_order.iter().filter(|name| self.interned.contains(*name)) {
            let Some(class) = silent(classes, name) else { continue };
            for Member { name: field, descriptor, access, .. } in &class.fields {
                let field = MemberRef { class: name, name: field, descriptor };
                let id = MemberId::declared(field, access & ACC_STATIC != 0);
                all.insert(id.clone(), Rc::new(id));
            }
        }
        let known = self.fields.borrow();
        let mut references: Vec<_> = known.iter().collect();
        references.sort_by_key(|(id, _)| (&id.class, &id.name, &id.descriptor));
        for (reference, field) in references {
            // The original looks fields up by their descriptor, whose hash code is this one.
            let key = MemberId { is_resolved: true, ..reference.clone() };
            all.insert(key, field.clone());
        }
        all.iter().map(|(_, field)| field.clone()).collect()
    }

    /// `XFactory.createXMethod`, which does not look into interfaces.
    pub fn method(&self, classes: &Classes, method: MemberRef, is_static: bool) -> Rc<MemberId> {
        if let Some(known) = known(&self.methods, method, is_static) {
            return known;
        }
        let wanted = MemberId::unresolved(method, is_static);
        let class_of = |name: &str| silent(classes, name);
        let found = self.resolve(&self.methods, wanted, class_of, |class| &class.methods, |class| {
            class.superclass.iter().cloned().collect()
        });
        if !found.is_resolved && found.class == method.class {
            self.check_parameters(classes, &found);
            self.unresolved.borrow_mut().push(found.clone());
        }
        found
    }

    /// Throws if the class of a parameter is broken, and leaves the method unknown.
    fn check_parameters(&self, classes: &Classes, method: &MemberId) {
        if !self.has_obligations.get() || !classes.has_broken() || method.class.starts_with("java") {
            return;
        }
        for kind in argument_types(&method.descriptor) {
            let class = kind.strip_prefix('L').and_then(|name| name.strip_suffix(';'));
            if let Some(broken) = class.filter(|name| classes.is_broken(name)) {
                self.methods.borrow_mut().remove(method);
                classes.check(broken);
            }
        }
    }

    pub fn unresolved_methods_after(&self, count: usize) -> Vec<Rc<MemberId>> {
        self.unresolved.borrow()[count..].to_vec()
    }

    /// `XFactory.createReferencedXMethod`: sees through the compiler's `access$` methods.
    pub fn called_method(
        &self,
        classes: &Classes,
        method: MemberRef,
        is_static: bool,
    ) -> Rc<MemberId> {
        let method = self.method(classes, method, is_static);
        match self.accessed(classes, &method) {
            Some(Accessed::Method(target)) => {
                self.method(classes, target.as_ref(), target.is_static)
            }
            _ => method,
        }
    }

    /// What a method does if it is one of the compiler's `access$` methods.
    pub fn accessed(&self, classes: &Classes, method: &MemberId) -> Option<Accessed> {
        if !method.name.starts_with("access$") {
            return None;
        }
        let class = silent(classes, &method.class)?;
        accessed_member(&class, method.find_in(&class.methods)?)
    }

    fn resolve(
        &self,
        known: &Resolved,
        wanted: MemberId,
        class_of: impl Fn(&str) -> Option<Rc<ClassFile>>,
        declared: impl Fn(&ClassFile) -> &[Member],
        parents: impl Fn(&ClassFile) -> Vec<String>,
    ) -> Rc<MemberId> {
        let mut found = None;
        let mut work = VecDeque::from([wanted.class.clone()]);
        while let Some(name) = work.pop_front() {
            let candidate = wanted.in_class(&name);
            if let Some(member) = known.borrow().get(&candidate) {
                found = Some(member.clone());
                break;
            }
            let Some(class) = class_of(&name) else { break };
            if self.interned.contains(&name) && candidate.find_in(declared(&class)).is_some() {
                found = Some(Rc::new(MemberId { is_resolved: true, ..candidate }));
                break;
            }
            work.extend(parents(&class));
        }
        let member = found.unwrap_or_else(|| Rc::new(wanted.clone()));
        known.borrow_mut().insert(wanted, member.clone());
        member
    }
}

