//! Port of `BugInstance`.

use std::cmp::Ordering;
use std::collections::BTreeMap;

use md5::{Digest, Md5};

use super::catalog::{BugPattern, Catalog};
use super::message_format::{format_message, format_with_default};
use super::ranker::adjust_rank;
use super::{
    BugAnnotation, ClassAnnotation, FieldAnnotation, History, LocalVariableAnnotation,
    MethodAnnotation, SourceLine, TypeAnnotation,
};
use crate::java::{compare_strings, string_hash, JavaHash};

pub const HIGH_PRIORITY: i32 = 1;
pub const NORMAL_PRIORITY: i32 = 2;
pub const LOW_PRIORITY: i32 = 3;
pub const EXP_PRIORITY: i32 = 4;
pub const IGNORE_PRIORITY: i32 = 5;

#[derive(Clone)]
pub struct BugInstance {
    pub pattern: &'static BugPattern,
    pub priority: i32,
    pub annotations: Vec<BugAnnotation>,
    pub properties: BTreeMap<&'static str, String>,
    /// Short name of the detector that found it, set when it is reported.
    pub detector: Option<&'static str>,
    pub history: History,
    /// The instance hash in the report that the bug was read from.
    pub old_hash: Option<String>,
}

impl PartialEq for BugInstance {
    fn eq(&self, other: &Self) -> bool {
        self.is_equal(other)
    }
}

impl Eq for BugInstance {}

impl JavaHash for BugInstance {
    fn java_hash(&self) -> i32 {
        self.java_hash()
    }
}

/// Defines a getter for the first annotation with a default role, else the first of its type.
macro_rules! primary {
    ($getter:ident, $variant:ident, $annotation:ty) => {
        pub fn $getter(&self) -> Option<&$annotation> {
            let mut all = self.annotations.iter().filter_map(|a| match a {
                BugAnnotation::$variant(annotation) => Some(annotation),
                _ => None,
            });
            all.clone().find(|a| a.role.ends_with("DEFAULT")).or_else(|| all.next())
        }
    };
}

impl BugInstance {
    primary!(primary_class, Class, ClassAnnotation);
    primary!(primary_method, Method, MethodAnnotation);
    primary!(primary_field, Field, FieldAnnotation);
    primary!(primary_type, Type, TypeAnnotation);

    /// The first one, whatever its role.
    pub fn primary_local_variable(&self) -> Option<&LocalVariableAnnotation> {
        self.annotations.iter().find_map(|a| match a {
            BugAnnotation::LocalVariable(variable) => Some(variable),
            _ => None,
        })
    }

    pub fn new(kind: &str, priority: i32) -> Self {
        Self::with_pattern(Catalog::get().pattern(kind), priority)
    }

    pub fn with_pattern(pattern: &'static BugPattern, priority: i32) -> Self {
        Self {
            pattern,
            priority: bounded_priority(priority),
            annotations: Vec::new(),
            properties: BTreeMap::new(),
            detector: None,
            history: History::default(),
            old_hash: None,
        }
    }

    pub fn is_hash_consistent(&self) -> bool {
        self.old_hash.as_ref().is_none_or(|old| *old == self.instance_hash())
    }

    pub fn rank(&self) -> i32 {
        adjust_rank(self.pattern.base_rank, self.priority)
    }

    /// The pattern's own CWE, else that of its bug code; 0 if neither has one.
    pub fn cwe(&self) -> u32 {
        match self.pattern.cwe {
            0 => Catalog::get().code(&self.pattern.abbrev).map_or(0, |code| code.cwe),
            cwe => cwe,
        }
    }

    /// `getMessageWithoutPrefix`
    pub fn message(&self) -> String {
        let format = self.pattern.long_description.replace("BUG_PATTERN", &self.pattern.kind);
        format_message(&format, &self.annotations, self.primary_class())
    }

    pub fn abridged_message(&self) -> String {
        let format = self.pattern.long_description.replace("BUG_PATTERN", &self.pattern.kind);
        let format = format.replace(" in {1}", "");
        format_with_default(&format, &self.annotations, self.primary_class(), "givenClass")
    }

    /// `getMessage`
    pub fn message_with_code(&self) -> String {
        format!("{}: {}", self.pattern.abbrev, self.message())
    }

    /// Panics without a class, method or field annotation, as the original throws.
    pub fn primary_source_line(&self) -> &SourceLine {
        let mut known = self.annotations.iter().filter_map(|a| match a {
            BugAnnotation::SourceLine(line) if !line.is_unknown() => Some(line),
            _ => None,
        });
        known
            .clone()
            .find(|line| line.role == SourceLine::DEFAULT_ROLE)
            .or_else(|| known.next())
            .or_else(|| self.primary_method().and_then(|m| m.source_lines.as_ref()))
            .or_else(|| self.primary_field().map(|f| &f.source_lines))
            .or_else(|| self.primary_class().map(|c| &c.source_lines))
            .expect("a bug has a class annotation")
    }

    /// Undoes what later bugs changed in the source lines that they share with this one.
    pub fn as_found(mut self) -> Self {
        for annotation in &mut self.annotations {
            if let BugAnnotation::SourceLine(line) = annotation {
                line.role = line.role_when_found.take().unwrap_or(line.role);
            }
        }
        self
    }

    pub fn instance_key(&self) -> String {
        instance_key_of(&self.pattern.kind, &self.annotations)
    }

    pub fn instance_hash(&self) -> String {
        instance_hash_of(&self.pattern.kind, &self.annotations)
    }

    /// `BugInstance.hashCode`
    pub fn java_hash(&self) -> i32 {
        let own = string_hash(&self.pattern.kind).wrapping_add(self.priority);
        self.annotations.iter().fold(own, |sum, part| sum.wrapping_add(part.java_hash()))
    }

    /// `BugInstance.equals`
    pub fn is_equal(&self, other: &Self) -> bool {
        self.pattern.kind == other.pattern.kind
            && self.priority == other.priority
            && self.annotations.len() == other.annotations.len()
            && self.annotations.iter().zip(&other.annotations).all(|(a, b)| a.is_equal(b))
    }

    /// Report order; bugs that compare equal are duplicates.
    pub fn compare(&self, other: &Self) -> Ordering {
        compare_strings(self.primary_class_name(), other.primary_class_name())
            .then_with(|| self.pattern.kind.cmp(&other.pattern.kind))
            .then_with(|| self.priority.cmp(&other.priority))
            .then_with(|| {
                let pairs = self.annotations.iter().zip(&other.annotations);
                pairs.map(|(a, b)| a.compare(b)).find(|o| o.is_ne()).unwrap_or(Ordering::Equal)
            })
            .then_with(|| self.annotations.len().cmp(&other.annotations.len()))
    }

    fn primary_class_name(&self) -> &str {
        self.primary_class().map_or("", |class| &class.class_name)
    }
}

pub fn bounded_priority(priority: i32) -> i32 {
    priority.clamp(HIGH_PRIORITY, IGNORE_PRIORITY)
}

/// `getInstanceHash`, without leading zeros because the original goes through `BigInteger`.
pub fn instance_hash_of(kind: &str, annotations: &[BugAnnotation]) -> String {
    let hash = md5_hex(instance_key_of(kind, annotations).as_bytes());
    let trimmed = hash.trim_start_matches('0');
    if trimmed.is_empty() { "0".to_owned() } else { trimmed.to_owned() }
}

fn instance_key_of(kind: &str, annotations: &[BugAnnotation]) -> String {
    let mut key = kind.to_owned();
    for annotation in annotations.iter().filter(|a| a.is_in_hash()) {
        key.push(':');
        key.push_str(&annotation.format("hash", None).unwrap_or_default());
    }
    key
}

pub fn md5_hex(data: &[u8]) -> String {
    Md5::digest(data).iter().map(|byte| format!("{byte:02x}")).collect()
}
