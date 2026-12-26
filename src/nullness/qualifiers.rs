//! Port of `TypeQualifierValue`: the type qualifiers that were seen so far.

use std::cell::{Ref, RefCell};

use super::annotated::{class_of, declared_on};
use super::resolver::{element, NONNULL};
use super::validators::{ValidatorId, Validators};
use super::When;
use crate::analysis::Classes;
use crate::classfile::annotations::{Annotation, ElementValue};
use crate::classfile::{ClassFile, Constant};
use crate::java::{double_to_string, float_to_string, string_hash, JavaHash, JavaHashMap};

const EXCLUSIVE: &str = "javax/annotation/meta/Exclusive";
const EXHAUSTIVE: &str = "javax/annotation/meta/Exhaustive";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct QualifierId(usize);

/// An annotation class together with the `value` of an annotation.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Key {
    class: String,
    value: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Value {
    /// The tag of the element in the class file.
    kind: u8,
    text: String,
    hash: i32,
}

#[derive(Debug, Clone)]
pub struct TypeQualifier {
    /// Slashed.
    pub class: String,
    /// `toString` of the value.
    pub value: Option<String>,
    pub is_strict: bool,
    pub is_exclusive: bool,
    pub is_exhaustive: bool,
    pub validator: Option<ValidatorId>,
}

pub struct Qualifiers {
    pub validators: RefCell<Validators>,
    all: RefCell<Vec<TypeQualifier>>,
    ids: RefCell<JavaHashMap<Key, QualifierId>>,
}

impl QualifierId {
    pub const NONNULL: Self = Self(0);

    pub(super) fn index(self) -> usize {
        self.0
    }
}

impl JavaHash for Key {
    fn java_hash(&self) -> i32 {
        let value = self.value.as_ref().map_or(0, |value| value.hash.wrapping_mul(37));
        string_hash(&self.class).wrapping_add(value)
    }
}

impl JavaHash for QualifierKey {
    fn java_hash(&self) -> i32 {
        self.hash
    }
}

/// Puts qualifiers into a `HashSet` in the order of the original.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QualifierKey {
    pub id: QualifierId,
    hash: i32,
}

impl Value {
    fn of(value: &ElementValue) -> Self {
        let (kind, hash, text) = match value {
            ElementValue::Constant { tag, value } => {
                let (hash, text) = describe_constant(*tag, value);
                (*tag, hash, text)
            }
            ElementValue::Enum { descriptor, name } => {
                let class = descriptor.trim_start_matches('L').trim_end_matches(';');
                let hash = string_hash(class).wrapping_add(string_hash(name).wrapping_mul(37));
                (b'e', hash, format!("{}.{name}", class.replace('/', ".")))
            }
            ElementValue::Class(descriptor) => {
                (b'c', type_hash(descriptor), descriptor.clone())
            }
            // TODO: two arrays or annotations are never equal in the original.
            ElementValue::Annotation(annotation) => (b'@', 0, format!("{annotation:?}")),
            ElementValue::Array(values) => (b'[', 0, format!("{values:?}")),
        };
        Self { kind, text, hash }
    }
}

/// `hashCode` and `toString` of the boxed value.
fn describe_constant(tag: u8, value: &Constant) -> (i32, String) {
    let fold = |bits: u64| (bits ^ (bits >> 32)) as i32;
    match value {
        Constant::Utf8(text) => (string_hash(text), text.clone()),
        Constant::Integer(value) if tag == b'Z' => match *value {
            0 => (1237, "false".to_owned()),
            _ => (1231, "true".to_owned()),
        },
        Constant::Integer(value) if tag == b'C' => {
            let unit = *value as u16;
            (i32::from(unit), String::from_utf16_lossy(&[unit]))
        }
        Constant::Integer(value) => (*value, value.to_string()),
        Constant::Long(value) => (fold(*value as u64), value.to_string()),
        Constant::Float(value) => (value.to_bits() as i32, float_to_string(*value)),
        Constant::Double(value) => (fold(value.to_bits()), double_to_string(*value)),
        _ => (0, String::new()),
    }
}

/// `org.objectweb.asm.Type.hashCode`
fn type_hash(descriptor: &str) -> i32 {
    const PRIMITIVES: &str = "VZCBSIFJD";
    let (sort, name) = match descriptor.strip_prefix('L') {
        Some(name) => (10, name.trim_end_matches(';')),
        None if descriptor.starts_with('[') => (9, descriptor),
        None => (PRIMITIVES.find(descriptor).unwrap_or(0) as i32, ""),
    };
    let add = |hash: i32, unit: u16| hash.wrapping_add(i32::from(unit)).wrapping_mul(17);
    name.encode_utf16().fold(13 * sort, add)
}

impl TypeQualifier {
    fn new(classes: &Classes, key: &Key) -> Self {
        let class = classes.problems.check_anywhere(classes.get(&key.class));
        let is_marked = |annotation| class.as_ref().is_some_and(|c| marks_value(c, annotation));
        let is_exhaustive = is_marked(EXHAUSTIVE);
        Self {
            class: key.class.clone(),
            value: key.value.as_ref().map(|value| value.text.clone()),
            is_strict: class.as_ref().is_some_and(|class| !has_when(class)),
            is_exclusive: is_exhaustive || is_marked(EXCLUSIVE),
            is_exhaustive,
            validator: None,
        }
    }
}

fn has_when(class: &ClassFile) -> bool {
    let is_when = |name: &str, descriptor: &str| {
        name == "when" && descriptor == "()Ljavax/annotation/meta/When;"
    };
    class.methods.iter().any(|method| is_when(&method.name, &method.descriptor))
}

/// Whether the method `value` has an annotation.
fn marks_value(class: &ClassFile, annotation: &str) -> bool {
    let mut methods = class.methods.iter();
    let value = methods.find(|m| m.name == "value" && m.descriptor.starts_with("()"));
    value.is_some_and(|value| {
        declared_on(class, &value.attributes).contains_key(&annotation.to_owned())
    })
}

impl Qualifiers {
    /// The original looks at `@Nonnull` before anything else.
    pub fn new(classes: &Classes) -> Self {
        let validators = RefCell::new(Validators::new());
        let this = Self { validators, all: RefCell::default(), ids: RefCell::default() };
        this.of_key(classes, Key { class: NONNULL.to_owned(), value: None }, None);
        this
    }

    /// `constructTypeQualifierAnnotation`
    pub fn read(&self, classes: &Classes, annotation: &Annotation) -> (QualifierId, When) {
        let class = class_of(annotation).to_owned();
        let element = element(annotation, "value");
        let key = Key { class, value: element.map(Value::of) };
        (self.of_key(classes, key, element), When::of(annotation))
    }

    /// `element` is what the value of the key was made of.
    fn of_key(&self, classes: &Classes, key: Key, element: Option<&ElementValue>) -> QualifierId {
        if let Some(id) = self.ids.borrow().get(&key) {
            return *id;
        }
        let mut qualifier = TypeQualifier::new(classes, &key);
        if classes.get(&key.class).is_ok() {
            let mut validators = self.validators.borrow_mut();
            qualifier.validator = validators.construct(classes, &key.class, element.cloned());
        }
        let mut all = self.all.borrow_mut();
        let id = QualifierId(all.len());
        all.push(qualifier);
        self.ids.borrow_mut().insert(key, id);
        id
    }

    pub fn get(&self, id: QualifierId) -> Ref<'_, TypeQualifier> {
        Ref::map(self.all.borrow(), |all| &all[id.0])
    }

    /// `getAllKnownTypeQualifiers`
    pub fn known(&self) -> Vec<QualifierKey> {
        let ids = self.ids.borrow();
        ids.iter().map(|(key, id)| QualifierKey { id: *id, hash: key.java_hash() }).collect()
    }

    /// `getComplementaryExclusiveTypeQualifierValue`: the same annotation with other values.
    pub fn others(&self, id: QualifierId) -> Vec<QualifierId> {
        let class = &self.get(id).class;
        let known = self.known().into_iter().map(|key| key.id);
        known.filter(|other| *other != id && self.get(*other).class == *class).collect()
    }

    pub fn key(&self, id: QualifierId) -> QualifierKey {
        let known = self.known();
        *known.iter().find(|key| key.id == id).expect("ids are only made for known qualifiers")
    }
}

#[cfg(test)]
mod tests {
    use super::type_hash;

    #[test]
    fn hashes_types_like_asm() {
        assert_eq!(type_hash("I"), 65);
        assert_eq!(type_hash("La;"), (130 + 97) * 17);
        assert_eq!(type_hash("[I"), ((117 + 91) * 17 + 73) * 17);
    }
}
