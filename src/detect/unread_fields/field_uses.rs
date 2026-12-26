//! Port of `UnreadFieldsData`: how the classes visited so far use fields.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use crate::analysis::{MemberId, ProgramPoint, ProgramPoints};
use crate::bugs::SourceLine;

pub type FieldSet = HashSet<Rc<MemberId>>;

/// Class names are dotted, annotations as well.
#[derive(Default)]
pub struct FieldUses {
    pub assumed_non_null: HashMap<Rc<MemberId>, ProgramPoints>,
    pub thread_locals_set_in_constructor: HashMap<Rc<MemberId>, ProgramPoint>,
    pub container_fields: FieldSet,
    pub unknown_annotations: HashMap<Rc<MemberId>, Vec<String>>,
    pub abstract_classes: HashSet<String>,
    pub with_concrete_subclass: HashSet<String>,
    pub scanned_classes: HashSet<String>,
    pub of_native_classes: FieldSet,
    pub of_serializable_or_native_classes: FieldSet,
    pub written: FieldSet,
    pub written_non_null: FieldSet,
    pub written_in_constructor: FieldSet,
    pub written_in_initialization: FieldSet,
    pub written_outside_initialization: FieldSet,
    pub read: FieldSet,
    pub constant: FieldSet,
    pub accesses: HashMap<Rc<MemberId>, SourceLine>,
    pub needs_outer_object_in_constructor: HashSet<String>,
    pub cannot_be_static: HashSet<String>,
    /// Slashed names, unlike the others. Grows while `ExplicitSerialization` runs.
    pub serialized_classes: HashSet<String>,
}

impl FieldUses {
    /// `Util.addTo` for the program points of a field.
    pub fn assume_non_null(&mut self, field: Rc<MemberId>, point: ProgramPoint) {
        let points = self.assumed_non_null.entry(field);
        // The capacity of the set that the original makes when it gets its second element.
        points.or_insert_with(|| ProgramPoints::with_capacity(3)).insert(point, ());
    }

    pub fn is_set_early_to_non_null(&self, field: &MemberId) -> bool {
        (self.written_in_constructor.contains(field) || self.written_in_initialization.contains(field))
            && self.written_non_null.contains(field)
    }

    pub fn annotations(&self, field: &MemberId) -> &[String] {
        self.unknown_annotations.get(field).map_or(&[], Vec::as_slice)
    }
}
