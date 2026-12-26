//! Port of `FieldSummary`: what the program stores in each field.

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

use super::constructor_calls::ConstructorCalls;
use super::item::{Item, ItemRef};
use super::merge::merge;
use crate::analysis::{FoundField, MemberId};
use crate::fast_hash::{FastMap, FastSet};

const ACC_VOLATILE: u16 = 0x0040;

type Fields = FastSet<Rc<MemberId>>;

/// Filled class by class. Later detectors of the same pass see what is known so far.
#[derive(Default)]
pub struct FieldSummary {
    values: RefCell<FastMap<Rc<MemberId>, ItemRef>>,
    written_outside_constructor: RefCell<Fields>,
    /// By the method that writes them.
    written: RefCell<FastMap<MemberId, Rc<Fields>>>,
    pub constructor_calls: RefCell<ConstructorCalls>,
    is_complete: bool,
    /// `AnalysisContext.unreadFieldsAvailable`
    pub knows_unread_fields: bool,
}

impl FieldSummary {
    pub fn is_complete(&self) -> bool {
        self.is_complete
    }

    /// A copy of what is known about the values of a field.
    pub fn value(&self, field: &FoundField) -> Item {
        match self.values.borrow().get(&field.id) {
            Some(value) if field.access & ACC_VOLATILE == 0 => value.borrow().clone(),
            _ => Item::new(&field.id.descriptor),
        }
    }

    /// Also for volatile fields, whose values the original does not trust.
    pub fn known_value(&self, field: &MemberId) -> Option<ItemRef> {
        self.values.borrow().get(field).cloned()
    }

    pub fn add_written_outside_constructor(&self, field: Rc<MemberId>) {
        self.written_outside_constructor.borrow_mut().insert(field);
    }

    /// Ignores the reasons for which a field may count as written without being so.
    pub fn is_written_outside_constructor(&self, field: &MemberId) -> bool {
        self.written_outside_constructor.borrow().contains(field)
    }

    /// `isWrittenOutsideOfConstructor`
    pub fn can_change(&self, field: &FoundField) -> bool {
        !field.is_final()
            && (!self.knows_unread_fields || self.is_written_outside_constructor(&field.id))
    }

    pub fn set_written_by(&self, method: MemberId, fields: Fields) {
        if !fields.is_empty() {
            self.written.borrow_mut().insert(method, fields.into());
        }
    }

    pub fn written_by(&self, method: &MemberId) -> Option<Rc<Fields>> {
        self.written.borrow().get(method).cloned()
    }

    pub fn add_value(&self, field: Rc<MemberId>, value: &ItemRef) {
        let value = match self.known_value(&field) {
            Some(known) => {
                let merged = merge(value, &known);
                merged.borrow_mut().clear_newly_allocated();
                merged
            }
            None if value.borrow().is_newly_allocated() => {
                let mut copy = value.borrow().clone();
                copy.clear_newly_allocated();
                copy.into_ref()
            }
            None => value.clone(),
        };
        self.values.borrow_mut().insert(field, value);
    }

    /// Ends the pass that fills it. Forgets the values of fields that can be changed through
    /// reflection.
    pub fn complete(&mut self, reflective_classes: &HashSet<String>) {
        self.is_complete = true;
        self.values.get_mut().retain(|field, value| {
            if reflective_classes.contains(&field.class) {
                return false;
            }
            value.borrow_mut().make_cross_method();
            *value.borrow() != Item::new(&field.descriptor)
        });
    }
}
