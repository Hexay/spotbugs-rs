//! Port of `FieldStoreTypeDatabase`: the types of everything that is stored in a field.

use std::collections::HashMap;

use super::property_database::{read_properties, write_properties};
use super::{Classes, MemberId};
use crate::java::JavaHashMap;
use crate::types::Type;

/// Descriptors by field, in the order of a `HashSet`.
#[derive(Default)]
pub struct StoredTypes(HashMap<MemberId, JavaHashMap<String, ()>>);

impl StoredTypes {
    pub fn add(&mut self, field: &MemberId, descriptor: String) {
        self.0.entry(field.clone()).or_default().insert(descriptor, ());
    }

    /// `None` if the text is not a database.
    pub fn read(text: &str) -> Option<Self> {
        let mut types = Self::default();
        for property in read_properties(text) {
            let (field, descriptors) = property?;
            let mut set = JavaHashMap::new();
            let descriptors = descriptors.split(',').filter(|descriptor| !descriptor.is_empty());
            set.extend(descriptors.map(|descriptor| (descriptor.to_owned(), ())));
            types.0.insert(field, set);
        }
        Some(types)
    }

    /// Leaves out fields whose own type says as much, as `purgeBoringEntries` does.
    pub fn write(self, classes: &Classes) -> String {
        let is_interesting = |field: &MemberId, types: &JavaHashMap<String, ()>| {
            let declared = Type::from_descriptor(&field.descriptor);
            declared.is_reference() && !load_type(types, &declared, classes).java_equals(&declared)
        };
        let interesting = self.0.into_iter().filter(|(field, types)| is_interesting(field, types));
        let properties = interesting.map(|(field, types)| {
            let descriptors: Vec<&str> = types.keys().map(String::as_str).collect();
            (field, descriptors.join(","))
        });
        write_properties(properties, classes)
    }

    /// `None` if nothing is known about the field.
    pub fn load_type(&self, field: &MemberId, declared: &Type, classes: &Classes) -> Option<Type> {
        Some(load_type(self.0.get(field)?, declared, classes))
    }
}

/// `FieldStoreType.getLoadType`
fn load_type(types: &JavaHashMap<String, ()>, declared: &Type, classes: &Classes) -> Type {
    let types = types.keys().map(|descriptor| Type::from_descriptor(descriptor));
    let common = types.filter(Type::is_reference).reduce(|common, kind| {
        let merged = classes.first_common_superclass(&common, &kind);
        classes.problems.check(merged).unwrap_or(common)
    });
    common
        .filter(|common| classes.is_subtype_of(common, declared) == Ok(true))
        .unwrap_or_else(|| declared.clone())
}
