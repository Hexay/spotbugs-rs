//! The `equals` methods that a comparison may run.

use super::EQUALS;
use crate::analysis::{FoundMethod, MemberId};
use crate::bugs::{BugAnnotation, MethodAnnotation};
use crate::classfile::MemberRef;
use crate::detect::context::ClassContext;

/// `createClassDescriptorFromSignature`, which leaves the descriptors of arrays alone.
fn class_of(descriptor: &str) -> &str {
    descriptor.strip_prefix('L').map_or(descriptor, |name| name.trim_end_matches(';'))
}

impl ClassContext<'_> {
    /// For an object of the type that `descriptor` tells. There are none for arrays.
    pub fn equals_methods(&self, descriptor: &str) -> Vec<FoundMethod> {
        let shared = self.shared;
        let (name, equals) = EQUALS;
        let method = MemberRef { class: class_of(descriptor), name, descriptor: equals };
        shared.classes.call_targets(method, true, &shared.subtypes)
    }

    /// Whether all of these methods, and at least one, know objects of the other type.
    pub fn are_comparable(&self, targets: &[FoundMethod], other: &str) -> bool {
        let equality = &self.shared.equality;
        !targets.is_empty()
            && targets
                .iter()
                .all(|target| equality.might_be_equal(&target.id.class, class_of(other)))
    }

    /// `addEqualsMethodUsed`
    pub fn equals_used<'m>(
        &self,
        methods: impl ExactSizeIterator<Item = &'m MemberId>,
    ) -> Vec<BugAnnotation> {
        let limit = if methods.len() < 5 { methods.len() } else { 1 };
        let role = MethodAnnotation::EQUALS_USED_ROLE;
        methods.take(limit).map(|method| self.known_method(method, role)).collect()
    }
}
