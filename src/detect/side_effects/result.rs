use std::collections::HashSet;

use super::{returns_nothing, EffectCollector, MethodId, Status};
use crate::analysis::{
    accessed_member, Accessed, Classes, MemberId, MethodEffect, MethodEffects,
};
use crate::classfile::descriptor::return_type;

impl EffectCollector {
    pub fn finish(mut self, classes: &Classes) -> MethodEffects {
        self.resolve(classes);
        let is_impure_initializer = |(method, status): &(&MethodId, &Status)| {
            **status == Status::SideEffect && method.is_static && method.name == "<clinit>"
        };
        let impure_classes: HashSet<&str> = self
            .statuses
            .iter()
            .filter(is_impure_initializer)
            .map(|(method, _)| method.class.as_str())
            .collect();
        let effects = self.statuses.iter().filter_map(|(method, status)| {
            let effect = match status {
                Status::NoSideEffect { is_sure: true } if returns_nothing(method)
                    && method.name != "<init>" =>
                {
                    let is_generated = method.name == "maybeForceBuilderInitialization"
                        && method.descriptor == "()V";
                    let is_useless = self.useless_candidates.contains(method) && !is_generated;
                    is_useless.then_some(MethodEffect::Useless)?
                }
                Status::NoSideEffect { is_sure: true } => {
                    self.effect_of_pure(method, &impure_classes, classes)?
                }
                Status::ObjectOnly { is_sure: true } => MethodEffect::ObjectOnly,
                _ => return None,
            };
            Some((method.clone(), effect))
        });
        effects.collect()
    }

    fn effect_of_pure(
        &self,
        method: &MemberId,
        impure_classes: &HashSet<&str>,
        classes: &Classes,
    ) -> Option<MethodEffect> {
        let MemberId { class, name, descriptor, is_static, .. } = method;
        let is_method = |known: (&str, &str, &str)| {
            !is_static && known == (class.as_str(), name.as_str(), descriptor.as_str())
        };
        if is_method(("java/lang/Object", "getClass", "()Ljava/lang/Class;"))
            || name.starts_with("access$") && !calls_method(method, classes)
            || name.starts_with("jjStopStringLiteral")
        {
            return None;
        }
        if (*is_static || name == "<init>") && impure_classes.contains(class.as_str()) {
            return Some(MethodEffect::InitializesClass);
        }
        let returned = return_type(descriptor).strip_prefix('L').and_then(|t| t.strip_suffix(';'));
        let is_excluded = is_method(("java/lang/Class", "getName", "()Ljava/lang/String;"))
            || is_method(("java/lang/Object", "hashCode", "()I"))
            || self.static_getters.contains(method)
                && *is_static
                && !class.starts_with("java/")
                && returned.is_some_and(|returned| package_of(returned) == package_of(class));
        Some(if is_excluded { MethodEffect::NoneExcluded } else { MethodEffect::None })
    }
}

/// Whether an access method gives access to a method and not to a field.
fn calls_method(method: &MemberId, classes: &Classes) -> bool {
    let found = classes.find_declared_method(method.as_ref(), method.is_static);
    found.is_some_and(|found| {
        matches!(accessed_member(&found.class, found.member()), Some(Accessed::Method(_)))
    })
}

fn package_of(class: &str) -> &str {
    class.rsplit_once('/').map_or("", |(package, _)| package)
}
