//! Port of `SourceLineAnnotation`.

use std::cell::Cell;
use std::cmp::Ordering;
use std::rc::Rc;

use super::signature::package_of;
use crate::java::{compare_strings, string_hash};

pub const UNKNOWN_SOURCE_FILE: &str = "<Unknown>";

#[derive(Debug, Clone)]
pub struct SourceLine {
    /// Dotted.
    pub class_name: String,
    pub source_file: String,
    /// Lines and bytecode offsets are -1 when unknown.
    pub lines: (i32, i32),
    pub bytecode: (i32, i32),
    pub role: &'static str,
    /// The role that a report sees which prints at once, if a later bug changed it.
    pub role_when_found: Option<&'static str>,
    /// Whether the original adds one object twice to a bug. Reports then mark both as primary.
    pub is_repeated: bool,
    /// Set once a report has written it as the line of a bug without one. Later reports show it.
    pub is_synthetic: Cell<bool>,
    /// The same for an object that the original adds to several bugs.
    pub synthetic_mark: Option<Rc<Cell<bool>>>,
}

impl SourceLine {
    pub const DEFAULT_ROLE: &'static str = "SOURCE_LINE_DEFAULT";
    pub const ANOTHER_INSTANCE_ROLE: &'static str = "SOURCE_LINE_ANOTHER_INSTANCE";
    pub const CALLED_FROM_SUPERCLASS_ROLE: &'static str = "SOURCE_LINE_CALLED_FROM_SUPERCLASS_AT";
    pub const SET_TOO_LATE_ROLE: &'static str = "SOURCE_LINE_FIELD_SET_TOO_LATE_AT";
    pub const GENERATED_AT_ROLE: &'static str = "SOURCE_LINE_GENERATED_AT";
    pub const LAST_CHANGE_ROLE: &'static str = "SOURCE_LINE_LAST_CHANGE";
    pub const LOOP_BOTTOM_ROLE: &'static str = "SOURCE_LINE_LOOP_BOTTOM";
    pub const OBLIGATION_CREATED_ROLE: &'static str = "SOURCE_LINE_OBLIGATION_CREATED";
    pub const CREATED_BY_PARAMETER_ROLE: &'static str =
        "SOURCE_LINE_OBLIGATION_CREATED_BY_WILLCLOSE_PARAMETER";
    pub const PATH_CONTINUES_ROLE: &'static str = "SOURCE_LINE_PATH_CONTINUES";
    pub const VALUE_DOOMED_ROLE: &'static str = "SOURCE_LINE_VALUE_DOOMED";
    pub const VALUE_SOURCE_ROLE: &'static str = "SOURCE_LINE_VALUE_SOURCE";
    pub const SYNC_ACCESS_ROLE: &'static str = "SOURCE_LINE_SYNC_ACCESS";
    pub const UNSYNC_ACCESS_ROLE: &'static str = "SOURCE_LINE_UNSYNC_ACCESS";
    pub const UNREACHABLE_CODE_ROLE: &'static str = "SOURCE_UNREACHABLE_CODE";

    /// `createUnknown`, for a dotted name.
    pub fn unknown(class_name: String, source_file: Option<&str>) -> Self {
        Self {
            class_name,
            source_file: source_file.unwrap_or(UNKNOWN_SOURCE_FILE).to_owned(),
            lines: (-1, -1),
            bytecode: (-1, -1),
            role: Self::DEFAULT_ROLE,
            role_when_found: None,
            is_repeated: false,
            is_synthetic: Cell::new(false),
            synthetic_mark: None,
        }
    }

    /// `SourceLineAnnotation.equals`: bytecode offsets only count when the line is unknown.
    pub fn is_equal(&self, other: &Self) -> bool {
        let is_same_place = if self.lines.0 != -1 {
            self.lines == other.lines
        } else {
            self.bytecode == other.bytecode
        };
        is_same_place && self.role == other.role && self.class_name == other.class_name
    }

    /// `SourceLineAnnotation.hashCode`
    pub fn java_hash(&self) -> i32 {
        let (start, end) = if self.lines.0 != -1 { self.lines } else { self.bytecode };
        string_hash(&self.class_name)
            .wrapping_add(start)
            .wrapping_add(end.wrapping_mul(3))
            .wrapping_add(string_hash(self.role))
    }

    pub fn is_unknown(&self) -> bool {
        self.lines.0 < 0 || self.lines.1 < 0
    }

    pub fn source_path(&self) -> String {
        match package_of(&self.class_name) {
            "" => self.source_file.clone(),
            package => format!("{}/{}", package.replace('.', "/"), self.source_file),
        }
    }

    pub(super) fn format(&self, key: &str) -> Option<String> {
        let lines = match self.lines {
            _ if self.is_unknown() => String::new(),
            (start, end) if start == end => format!("line {start}"),
            (start, end) => format!("lines {start}-{end}"),
        };
        let bracketed = if lines.is_empty() { String::new() } else { format!(":[{lines}]") };
        Some(match key {
            "hash" => String::new(),
            "" => self.source_file.clone() + &bracketed,
            "lineNumber" => lines,
            "full" => self.source_path() + &bracketed,
            _ => return None,
        })
    }

    /// Two known lines compare equal when only their end differs, as in the original.
    pub(super) fn compare(&self, other: &Self) -> Ordering {
        let start = compare_strings(&self.class_name, &other.class_name)
            .then(self.lines.0.cmp(&other.lines.0));
        if start.is_ne() || self.lines.0 != -1 {
            return start;
        }
        self.lines.1.cmp(&other.lines.1).then(self.bytecode.cmp(&other.bytecode))
    }
}
