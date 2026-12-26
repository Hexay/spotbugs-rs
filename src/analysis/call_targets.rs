//! Port of the parts of `Hierarchy2` that find what a call may run, and of bridge methods.

use super::classes::{Classes, OBJECT};
use super::{FoundMethod, Subtypes};
use crate::classfile::descriptor::argument_types;
use crate::classfile::instructions::{op, Instructions};
use crate::classfile::{ClassFile, Member, MemberRef};

const ACC_FINAL: u16 = 0x0010;
const ACC_BRIDGE: u16 = 0x0040;
const ACC_SYNTHETIC: u16 = 0x1000;

impl Classes<'_> {
    /// `resolveVirtualMethodCallTargets`: the method that is found first and all known overrides.
    /// The class of `method` is that of the object. `can_be_subtype` is false if the object is
    /// known to be of exactly this class, or for `invokespecial`.
    pub fn call_targets(
        &self,
        method: MemberRef,
        can_be_subtype: bool,
        subtypes: &Subtypes,
    ) -> Vec<FoundMethod> {
        if self.get(method.class).is_err() {
            return Vec::new();
        }
        let first = self.find_invoked_method(method, false);
        let is_final = first.as_ref().is_some_and(|m| m.member().access & ACC_FINAL != 0);
        let mut targets: Vec<FoundMethod> = first.into_iter().collect();
        if is_final || !can_be_subtype || method.class == OBJECT {
            return targets;
        }
        for class in subtypes.all_in_order(self, method.class).iter() {
            if let Some(found) = self.find_declared_method(MemberRef { class, ..method }, false) {
                if !targets.iter().any(|known| known.id == found.id) {
                    targets.push(found);
                }
            }
        }
        targets
    }
}

/// `XMethod.bridgeTo`: the method that the compiler made `method` for.
pub fn bridged_method<'c>(class: &'c ClassFile, method: &Member) -> Option<&'c Member> {
    if method.access & ACC_BRIDGE == 0 {
        return None;
    }
    let is_synthetic = method.access & ACC_SYNTHETIC != 0;
    let called = called_with_same_name(class, method).filter(|_| is_synthetic);
    let descriptor = called.filter(|d| *d != method.descriptor).or_else(|| {
        let arguments = || argument_types(&method.descriptor);
        let is_match = |to: &&Member| {
            to.access & ACC_BRIDGE == 0
                && to.name == method.name
                && argument_types(&to.descriptor).eq(arguments())
        };
        class.methods.iter().rfind(is_match).map(|to| to.descriptor.as_str())
    })?;
    class.methods.iter().rfind(|to| to.name == method.name && to.descriptor == descriptor)
}

/// The descriptor of the first call to a method with the same name. The original overlooks calls
/// through interfaces and on arrays of primitives.
fn called_with_same_name<'c>(class: &'c ClassFile, method: &Member) -> Option<&'c str> {
    let calls = Instructions::new(&method.code()?.bytecode).map_while(Result::ok);
    let calls = calls.filter(|i| (op::INVOKEVIRTUAL..=op::INVOKESTATIC).contains(&i.opcode));
    let mut called = calls.filter_map(|call| class.constants.member(call.index()).ok());
    called
        .find(|called| {
            called.name == method.name
                && (!called.class.starts_with('[') || called.class.ends_with(';'))
        })
        .map(|called| called.descriptor)
}
