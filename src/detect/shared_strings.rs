//! Port of `HugeSharedStringConstants`: huge constants that are copied into several classes.

use std::collections::HashMap;

use super::context::{ClassContext, Shared};
use crate::bugs::{
    BugAnnotation, BugInstance, BugReporter, ClassAnnotation, IntAnnotation, HIGH_PRIORITY,
    LOW_PRIORITY, NORMAL_PRIORITY,
};
use crate::classfile::reader::Result;
use crate::classfile::{Attribute, Constant};
use crate::java::{compare_strings, string_hash, JavaHash, JavaHashMap};

const HUGE: usize = 500;

#[derive(PartialEq, Eq, Hash)]
struct Key {
    length: usize,
    hash: i32,
}

impl JavaHash for Key {
    fn java_hash(&self) -> i32 {
        string_hash(&format!("{}:{}", self.length, self.hash))
    }
}

struct Definition {
    class: ClassAnnotation,
    field: BugAnnotation,
}

#[derive(Default)]
pub struct SharedStrings {
    users: JavaHashMap<Key, Vec<ClassAnnotation>>,
    definitions: HashMap<Key, Definition>,
}

pub fn visit(
    strings: &mut SharedStrings,
    class: &ClassContext,
    _: &mut BugReporter,
) -> Result<()> {
    let constants = &class.class.constants;
    for constant in constants.iter() {
        let Constant::String(text) = constant else { continue };
        let Some(key) = key_if_huge(constants.utf8(*text)?) else { continue };
        let users = strings.users.compute_if_absent(key, Vec::new);
        if !users.iter().any(|user| user.class_name == class.class_name) {
            users.push(class.annotation());
        }
    }
    for field in &class.class.fields {
        for attribute in &field.attributes {
            let Attribute::ConstantValue(index) = attribute else { continue };
            let Constant::String(text) = constants.get(*index)? else { continue };
            let Some(key) = key_if_huge(constants.utf8(*text)?) else { continue };
            let field = BugAnnotation::Field(class.field_annotation(field));
            strings.definitions.insert(key, Definition { class: class.annotation(), field });
        }
    }
    Ok(())
}

pub fn report(strings: &mut SharedStrings, _: &Shared, bugs: &mut BugReporter) {
    for (key, users) in strings.users.iter_mut() {
        let Some(definition) = strings.definitions.remove(key) else { continue };
        let mut users = std::mem::take(users);
        let overhead = key.length * (users.len() - 1);
        let priority = match overhead / HUGE {
            0..=2 => continue,
            _ if overhead > 20 * HUGE => HIGH_PRIORITY,
            _ if overhead > 8 * HUGE => NORMAL_PRIORITY,
            _ => LOW_PRIORITY,
        };
        let occurrences = users.len() as i32;
        users.retain(|user| user.class_name != definition.class.class_name);
        users.sort_by(|a, b| compare_strings(&a.class_name, &b.class_name));
        let int = |value, role| BugAnnotation::Int(IntAnnotation { value, role });
        let mut bug = BugInstance::new("HSC_HUGE_SHARED_STRING_CONSTANT", priority);
        bug.annotations.extend([
            BugAnnotation::Class(definition.class),
            definition.field,
            int(key.length as i32, IntAnnotation::DEFAULT_ROLE),
            int(occurrences, IntAnnotation::OCCURRENCES_ROLE),
        ]);
        bug.annotations.extend(users.into_iter().map(BugAnnotation::Class));
        bugs.report(bug);
    }
}

fn key_if_huge(text: &str) -> Option<Key> {
    let length = text.encode_utf16().count();
    (length >= HUGE).then(|| Key { length, hash: string_hash(text) })
}
