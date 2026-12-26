//! Fields that are only ever set to null, or not at all.

use std::collections::HashMap;

use super::field_uses::FieldUses;
use crate::analysis::{MemberId, ProgramPoints};

/// How often such fields share a name, a class or an annotation. Many of them look like something
/// that sets fields through reflection.
#[derive(Default)]
pub(super) struct NullOnly<'f> {
    names: HashMap<&'f str, usize>,
    classes: HashMap<&'f str, usize>,
    annotations: HashMap<&'f str, usize>,
}

impl<'f> NullOnly<'f> {
    pub fn add(&mut self, field: &'f MemberId, uses: &'f FieldUses) {
        *self.names.entry(&field.name).or_default() += 1;
        *self.classes.entry(&field.class).or_default() += 1;
        let uses_of_value = uses.assumed_non_null.get(field).map_or(0, ProgramPoints::len);
        for annotation in uses.annotations(field) {
            *self.annotations.entry(annotation).or_default() += 3 + uses_of_value;
        }
    }

    /// For a field that was added.
    pub fn suggests_reflection(&self, field: &MemberId, uses: &FieldUses) -> bool {
        let annotations = uses.annotations(field).iter();
        let in_class = self.classes[field.class.as_str()];
        annotations.map(|a| self.annotations[a.as_str()]).any(|count| count > 15)
            || self.names[field.name.as_str()] > 8
            || in_class > 4
            || in_class > 2 && field.name.encode_utf16().count() == 1
    }
}
