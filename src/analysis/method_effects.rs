//! Port of `NoSideEffectMethodsDatabase`, which `FindNoSideEffectMethods` fills.

use std::collections::HashMap;
use std::rc::Rc;

use super::MemberId;

/// `MethodSideEffectStatus`
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MethodEffect {
    None,
    /// Has none, but there may be a reason to ignore the result.
    NoneExcluded,
    /// Returns nothing and seems to be useless.
    Useless,
    /// Has none itself, but may initialize its class.
    InitializesClass,
    ObjectOnly,
    /// Or unknown.
    SideEffect,
}

#[derive(Default)]
pub struct MethodEffects(HashMap<Rc<MemberId>, MethodEffect>);

impl FromIterator<(Rc<MemberId>, MethodEffect)> for MethodEffects {
    fn from_iter<I: IntoIterator<Item = (Rc<MemberId>, MethodEffect)>>(effects: I) -> Self {
        Self(effects.into_iter().collect())
    }
}

impl MethodEffects {
    /// `status`
    pub fn of(&self, method: &MemberId) -> MethodEffect {
        let known = match method.is_resolved {
            true => self.0.get(method),
            false => self.0.get(&MemberId { is_resolved: true, ..method.clone() }),
        };
        known.copied().unwrap_or(MethodEffect::SideEffect)
    }

    /// Whether a call leaves all fields alone.
    pub fn keeps_fields(&self, method: &MemberId) -> bool {
        !matches!(self.of(method), MethodEffect::SideEffect | MethodEffect::ObjectOnly)
    }
}
