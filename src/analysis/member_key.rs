//! Looks up a `MemberId` in a hash table without making one, which takes three allocations.

use std::borrow::Borrow;
use std::hash::{Hash, Hasher};

use super::MemberId;
use crate::classfile::MemberRef;

/// A reference that was not resolved yet.
pub(super) struct Wanted<'a> {
    pub member: MemberRef<'a>,
    pub is_static: bool,
}

pub(super) trait MemberKey {
    /// The fields of a `MemberId`, in their order, because both must have the same hash.
    fn parts(&self) -> (&str, &str, &str, bool, bool);
}

impl MemberKey for MemberId {
    fn parts(&self) -> (&str, &str, &str, bool, bool) {
        (&self.class, &self.name, &self.descriptor, self.is_static, self.is_resolved)
    }
}

impl MemberKey for Wanted<'_> {
    fn parts(&self) -> (&str, &str, &str, bool, bool) {
        let MemberRef { class, name, descriptor } = self.member;
        (class, name, descriptor, self.is_static, false)
    }
}

impl Hash for dyn MemberKey + '_ {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.parts().hash(state);
    }
}

impl PartialEq for dyn MemberKey + '_ {
    fn eq(&self, other: &Self) -> bool {
        self.parts() == other.parts()
    }
}

impl Eq for dyn MemberKey + '_ {}

impl<'a> Borrow<dyn MemberKey + 'a> for MemberId {
    fn borrow(&self) -> &(dyn MemberKey + 'a) {
        self
    }
}

#[cfg(test)]
mod tests {
    use super::{MemberKey, Wanted};
    use crate::analysis::MemberId;
    use crate::classfile::MemberRef;
    use crate::fast_hash::FastSet;

    #[test]
    fn finds_equal_members_only() {
        let member = MemberRef { class: "p/A", name: "run", descriptor: "()V" };
        let known: FastSet<MemberId> = [MemberId::unresolved(member, false)].into_iter().collect();
        let has = |member, is_static| {
            known.contains(&Wanted { member, is_static } as &dyn MemberKey)
        };
        assert!(has(member, false));
        assert!(!has(member, true));
        assert!(!has(MemberRef { name: "ru", descriptor: "n()V", ..member }, false));
    }
}
