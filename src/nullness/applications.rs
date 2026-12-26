//! Port of `TypeQualifierApplications`: which type qualifiers apply to an element, and how.

use super::annotated::{declared_on, of_method, of_parameter, Annotations};
use super::builtin::{self, Added};
use super::resolver::resolve_all;
use super::{Declaration, Element, NullnessLookup, QualifierId, When, ACC_PRIVATE};
use crate::analysis::{bridged_method, inner_class_access, MemberId};
use crate::classfile::annotations::Annotation;
use crate::classfile::descriptor::argument_count;

const ACC_VARARGS: u16 = 0x0080;

impl NullnessLookup<'_> {
    /// `getApplicableApplications`. The scopes around an element never have any for it.
    pub fn applications(&self, element: &Element) -> Vec<(QualifierId, When)> {
        self.applications_to(element, self.declaration(element).as_ref())
    }

    fn applications_to(
        &self,
        element: &Element,
        declaration: Option<&Declaration>,
    ) -> Vec<(QualifierId, When)> {
        let annotations = resolve_all(self.classes, &self.annotations(element, declaration));
        annotations.iter().map(|annotation| self.read(annotation)).collect()
    }

    fn read(&self, annotation: &Annotation) -> (QualifierId, When) {
        self.nullness.qualifiers.read(self.classes, annotation)
    }

    /// `extractAnnotation`, which does not get to know the annotations after the wanted one.
    pub(super) fn find(&self, id: QualifierId, found: &[Annotation]) -> Option<When> {
        let mut found = found.iter().map(|annotation| self.read(annotation));
        found.find(|(other, _)| *other == id).map(|(_, when)| when)
    }

    /// `getDirectTypeQualifierAnnotation`
    pub fn direct(&self, id: QualifierId, element: &Element) -> Option<When> {
        self.direct_on(id, element, self.declaration(element).as_ref())
    }

    fn direct_on(
        &self,
        id: QualifierId,
        element: &Element,
        declaration: Option<&Declaration>,
    ) -> Option<When> {
        let found = self.applications_to(element, declaration);
        found.into_iter().find(|(other, _)| *other == id).map(|(_, when)| when)
    }

    /// `getEffectiveTypeQualifierAnnotation`
    pub fn effective_for(&self, id: QualifierId, element: &Element) -> Option<When> {
        if let Element::Method(method) = element {
            let Self { classes, members, .. } = *self;
            let access = inner_class_access(&method.class, &method.name, classes, members);
            let access = classes.problems.check(access)?;
            if let Some(found) = access.filter(|found| found.access.is_load) {
                return self.effective_for(id, &Element::Field((*found.access.field.id).clone()));
            }
        }
        self.known_or_computed(id, element).or_else(|| self.exclusive(id, element))
    }

    /// `computeExclusiveQualifier`: what other values of the same annotation say about this one.
    fn exclusive(&self, id: QualifierId, element: &Element) -> Option<When> {
        let qualifiers = &self.nullness.qualifiers;
        let is_exhaustive = qualifiers.get(id).is_exhaustive;
        if !qualifiers.get(id).is_exclusive {
            return None;
        }
        let mut are_all_never = true;
        for other in qualifiers.others(id) {
            match self.known_or_computed(other, element) {
                Some(When::Always) => return Some(When::Never),
                Some(When::Never) => {}
                _ => are_all_never = false,
            }
        }
        (is_exhaustive && are_all_never).then_some(When::Always)
    }

    /// `computeEffectiveTypeQualifierAnnotation`
    fn known_or_computed(&self, id: QualifierId, element: &Element) -> Option<When> {
        let known = |all: &Vec<_>| -> Option<Option<When>> {
            let known: &std::collections::HashMap<_, _> = all.get(id.index())?;
            known.get(element).copied()
        };
        if let Some(known) = known(&self.nullness.known.borrow()) {
            return known;
        }
        let found = self.compute(id, element);
        let mut known = self.nullness.known.borrow_mut();
        if known.len() <= id.index() {
            known.resize_with(id.index() + 1, Default::default);
        }
        known[id.index()].insert(element.clone(), found);
        found
    }

    fn compute(&self, id: QualifierId, element: &Element) -> Option<When> {
        let member = element.member();
        let declaration = self.declaration(element);
        let access = declaration.as_ref().map_or(0, |found| found.member.access);
        if let Element::Parameter(_, parameter) = element {
            let count = argument_count(&member.descriptor);
            if access & ACC_VARARGS != 0 && parameter + 1 == count {
                return None;
            }
        }
        if let Some(when) = self.direct_on(id, element, declaration.as_ref()) {
            return Some(when);
        }
        let mut overrides = false;
        let is_inherited = !matches!(element, Element::Field(_))
            && !member.is_static
            && access & ACC_PRIVATE == 0
            && member.name != "<init>";
        if is_inherited {
            let inherited = self.inherited(id, element);
            let inherited = self.classes.problems.check_anywhere(inherited).unwrap_or_default();
            if inherited.when.is_some() {
                return inherited.when;
            }
            overrides = inherited.overrides;
        }
        self.default(id, element, declaration.as_ref(), overrides)
    }

    pub(super) fn annotations(
        &self,
        element: &Element,
        declaration: Option<&Declaration>,
    ) -> Annotations {
        let Added { fields, methods, parameters, .. } = &self.nullness.added;
        let declared = |read: &dyn Fn(&Declaration) -> Annotations| {
            declaration.map_or_else(Annotations::new, read)
        };
        let (mut annotations, added) = match element {
            Element::Field(field) => {
                let own = declared(&|d| declared_on(&d.class, &d.member.attributes));
                (own, fields.get(field))
            }
            Element::Method(method) => {
                (declared(&|d| of_method(&d.class, &d.member)), methods.get(method))
            }
            Element::Parameter(method, parameter) => {
                let own = declared(&|d| of_parameter(&d.class, &d.member, *parameter));
                let bridged = declaration.and_then(|d| bridged_method(&d.class, &d.member));
                let descriptor = bridged.map_or(&method.descriptor, |to| &to.descriptor).clone();
                let key = (MemberId { descriptor, ..method.clone() }, *parameter);
                (own, parameters.get(&key))
            }
        };
        builtin::extend(&mut annotations, added);
        annotations
    }
}
