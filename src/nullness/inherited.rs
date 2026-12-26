//! Ports of `ReturnTypeAnnotationAccumulator` and `ParameterAnnotationAccumulator`: what the
//! annotations of overridden methods say together.

use std::collections::HashSet;

use super::{Element, NullnessLookup, QualifierId, When};
use crate::analysis::{bridged_method, MemberId, MissingClass};
use crate::classfile::{ClassFile, MemberRef};

#[derive(Default)]
pub struct Inherited {
    pub when: Option<When>,
    /// Whether the method overrides any other.
    pub overrides: bool,
}

struct Traversal<'e> {
    method: &'e MemberId,
    /// The descriptor of the bridge method that the compiler made for this method.
    bridge: Option<String>,
    seen: HashSet<String>,
    /// Whether to go on with the supertypes. The answer does not matter if there is a bridge.
    visit: &'e mut dyn FnMut(MemberId) -> bool,
}

impl NullnessLookup<'_> {
    pub(super) fn inherited(
        &self,
        id: QualifierId,
        element: &Element,
    ) -> Result<Inherited, MissingClass> {
        let method = element.member();
        let mut overrides = false;
        let mut found = Vec::new();
        self.visit_overridden(method, &mut |other| {
            if other == *method {
                return true;
            }
            overrides = true;
            let overridden = match element {
                Element::Parameter(_, parameter) => Element::Parameter(other, *parameter),
                _ => Element::Method(other),
            };
            let when = self.effective_for(id, &overridden);
            found.extend(when);
            when.is_none()
        })?;
        let combine = match element {
            Element::Parameter(..) => combine_parameters,
            _ => combine_returned,
        };
        let mut found = found.into_iter();
        let first = found.next();
        let when = found.fold(first, |all, when| all.and_then(|all| combine(all, when)));
        Ok(Inherited { when, overrides })
    }

    /// `OverriddenMethodsVisitor`, which starts with the method itself.
    pub fn visit_overridden(
        &self,
        method: &MemberId,
        visit: &mut dyn FnMut(MemberId) -> bool,
    ) -> Result<(), MissingClass> {
        let class = self.classes.get_resolved(&method.class)?;
        let bridge = bridge_from(&class, method);
        let mut traversal = Traversal { method, bridge, seen: HashSet::new(), visit };
        self.traverse(&method.class, &mut traversal)
    }

    /// Superclass first, then interfaces.
    fn traverse(&self, name: &str, traversal: &mut Traversal) -> Result<(), MissingClass> {
        if !traversal.seen.insert(name.to_owned()) {
            return Ok(());
        }
        let class = self.classes.get_resolved(name)?;
        if !self.visit(name, traversal) {
            return Ok(());
        }
        for supertype in class.superclass.iter().chain(&class.interfaces) {
            self.traverse(supertype, traversal)?;
        }
        Ok(())
    }

    fn visit(&self, class: &str, traversal: &mut Traversal) -> bool {
        let own = traversal.method;
        let find = |descriptor: &str| {
            let method = MemberRef { class, name: &own.name, descriptor };
            self.classes.find_declared_method(method, false).map(|found| found.id)
        };
        let bridge = traversal.bridge.as_ref().filter(|_| class != own.class);
        let method = find(&own.descriptor).or_else(|| find(bridge?));
        method.is_none_or(|method| (traversal.visit)(method) || traversal.bridge.is_some())
    }
}

/// `XMethod.bridgeFrom`
fn bridge_from(class: &ClassFile, method: &MemberId) -> Option<String> {
    let own = method.find_in(&class.methods).filter(|_| method.is_resolved)?;
    let is_bridge = |from: &&_| bridged_method(class, from).is_some_and(|to| std::ptr::eq(to, own));
    class.methods.iter().rfind(is_bridge).map(|from| from.descriptor.clone())
}

/// `None` stands for a contradiction.
fn combine_returned(a: When, b: When) -> Option<When> {
    use When::{Always, Maybe, Never, Unknown};
    match (a, b) {
        (Never, Always | Unknown) | (Always | Unknown, Never) => None,
        (Never, _) | (_, Never) => Some(Never),
        (Always, _) | (_, Always) => Some(Always),
        (Unknown, _) | (_, Unknown) => Some(Unknown),
        (Maybe, Maybe) => Some(Maybe),
    }
}

fn combine_parameters(a: When, b: When) -> Option<When> {
    use When::{Always, Maybe, Never, Unknown};
    Some(match (a, b) {
        (Never, Never) => Never,
        (Never, Unknown) | (Unknown, Never) => Unknown,
        (Never | Maybe, _) | (_, Never | Maybe) => Maybe,
        (Unknown, _) | (_, Unknown) => Unknown,
        (Always, Always) => Always,
    })
}
