//! Ports of `StringAnnotation`, `IntAnnotation`, `TypeAnnotation` and `LocalVariableAnnotation`.

use std::collections::HashSet;

use super::signature::{package_of, parse_type, remove_package, shorten};
use super::{ClassAnnotation, SourceLine};

#[derive(Debug, Clone)]
pub struct StringAnnotation {
    pub value: String,
    pub role: &'static str,
}

#[derive(Debug, Clone)]
pub struct IntAnnotation {
    pub value: i32,
    pub role: &'static str,
}

#[derive(Debug, Clone)]
pub struct LocalVariableAnnotation {
    /// `?` when unknown.
    pub name: String,
    pub register: i32,
    pub pc: i32,
    pub role: &'static str,
}

#[derive(Debug, Clone)]
pub struct TypeAnnotation {
    pub descriptor: String,
    pub role: &'static str,
    /// Such as `<java.lang.String>`. Only types from the type analysis have them.
    pub type_parameters: Option<String>,
    /// Only for classes.
    pub source_lines: Option<SourceLine>,
}

impl TypeAnnotation {
    pub const DEFAULT_ROLE: &'static str = "TYPE_DEFAULT";
    pub const FOUND_ROLE: &'static str = "TYPE_FOUND";
    pub const EXPECTED_ROLE: &'static str = "TYPE_EXPECTED";
    pub const CLOSEIT_ROLE: &'static str = "TYPE_CLOSEIT";
    pub const UNHASHABLE_ROLE: &'static str = "TYPE_UNHASHABLE";

    pub(super) fn format(&self, key: &str, primary: Option<&ClassAnnotation>) -> Option<String> {
        let name = parse_type(&self.descriptor).0.replace("java.lang.", "");
        let name = match key {
            "givenClass" => shorten(package_of(&primary?.class_name), &name).to_owned(),
            "excludingPackage" => remove_package(&name).to_owned(),
            _ => name,
        };
        let parameters = self.type_parameters.as_deref().filter(|_| key != "hash");
        Some(name + parameters.unwrap_or_default())
    }
}

impl StringAnnotation {
    pub const DEFAULT_ROLE: &'static str = "STRING_DEFAULT";
    pub const CONSTANT_ROLE: &'static str = "STRING_CONSTANT";
    pub const NONSTRING_CONSTANT_ROLE: &'static str = "STRING_NONSTRING_CONSTANT";
    pub const PARAMETER_NAME_ROLE: &'static str = "STRING_PARAMETER_NAME";
    pub const ERROR_MESSAGE_ROLE: &'static str = "STRING_ERROR_MSG";
    pub const FORMAT_ROLE: &'static str = "STRING_FORMAT_STRING";
    pub const REGEX_ROLE: &'static str = "STRING_REGEX";
    pub const MESSAGE_ROLE: &'static str = "STRING_MESSAGE";
    pub const REMAINING_OBLIGATIONS_ROLE: &'static str = "STRING_REMAINING_OBLIGATIONS";
    pub const TYPE_QUALIFIER_ROLE: &'static str = "STRING_TYPE_QUALIFIER";

    /// `StringAnnotation.fromRawString`
    pub fn from_raw(value: &str) -> Self {
        let escaped = value.replace('\\', "\\\\").replace('\r', "\\r").replace('\n', "\\n");
        Self { value: escaped, role: Self::DEFAULT_ROLE }
    }
}

impl IntAnnotation {
    pub const DEFAULT_ROLE: &'static str = "INT_DEFAULT";
    pub const VALUE_ROLE: &'static str = "INT_VALUE";
    pub const MIN_VALUE_ROLE: &'static str = "INT_MIN_VALUE";
    pub const MAX_VALUE_ROLE: &'static str = "INT_MAX_VALUE";
    pub const OCCURRENCES_ROLE: &'static str = "INT_OCCURRENCES";
    pub const SHIFT_ROLE: &'static str = "INT_SHIFT";
    pub const OBLIGATIONS_REMAINING_ROLE: &'static str = "INT_OBLIGATIONS_REMAINING";
    pub const SYNC_PERCENT_ROLE: &'static str = "INT_SYNC_PERCENT";

    pub(super) fn is_significant(&self) -> bool {
        !matches!(self.role, Self::SYNC_PERCENT_ROLE | Self::OCCURRENCES_ROLE)
    }

    pub(super) fn format(&self, key: &str) -> String {
        match key {
            "hash" if self.is_significant() => self.value.to_string(),
            "hash" => String::new(),
            _ => short_integer(self.value),
        }
    }
}

impl LocalVariableAnnotation {
    pub const DEFAULT_ROLE: &'static str = "LOCAL_VARIABLE_DEFAULT";
    pub const NAMED_ROLE: &'static str = "LOCAL_VARIABLE_NAMED";
    pub const DID_YOU_MEAN_ROLE: &'static str = "LOCAL_VARIABLE_DID_YOU_MEAN";
    pub const VALUE_OF_ROLE: &'static str = "LOCAL_VARIABLE_VALUE_OF";
    pub const VALUE_DOOMED_ROLE: &'static str = "LOCAL_VARIABLE_VALUE_DOOMED";
    pub const VALUE_DOOMED_NAMED_ROLE: &'static str = "LOCAL_VARIABLE_VALUE_DOOMED_NAMED";
    pub const PARAMETER_VALUE_SOURCE_ROLE: &'static str = "LOCAL_VARIABLE_PARAMETER_VALUE_SOURCE";
    pub const PARAMETER_VALUE_SOURCE_NAMED_ROLE: &'static str =
        "LOCAL_VARIABLE_PARAMETER_VALUE_SOURCE_NAMED";
    pub const INVOKED_ON_ROLE: &'static str = "LOCAL_VARIABLE_INVOKED_ON";
    pub const ARGUMENT_ROLE: &'static str = "LOCAL_VARIABLE_ARGUMENT";
    pub const PARAMETER_ROLE: &'static str = "LOCAL_VARIABLE_PARAMETER";
    pub const PARAMETER_NAMED_ROLE: &'static str = "LOCAL_VARIABLE_PARAMETER_NAMED";
    const UNKNOWN_ROLE: &'static str = "LOCAL_VARIABLE_UNKNOWN";
    const UNKNOWN_NAME: &'static str = "?";

    pub fn new(name: Option<&str>, register: i32, pc: i32) -> Self {
        Self {
            name: name.unwrap_or(Self::UNKNOWN_NAME).to_owned(),
            register,
            pc,
            role: if name.is_some() { Self::NAMED_ROLE } else { Self::UNKNOWN_ROLE },
        }
    }

    pub(super) fn is_significant(&self) -> bool {
        self.name != Self::UNKNOWN_NAME
    }

    pub(super) fn format(&self, key: &str) -> String {
        match key {
            "hash" if self.register < 0 => "??".to_owned(),
            "hash" => self.name.clone(),
            _ if self.register < 0 => Self::UNKNOWN_NAME.to_owned(),
            "register" => self.register.to_string(),
            "pc" => self.pc.to_string(),
            "name" | "givenClass" => self.name.clone(),
            _ if self.is_significant() => self.name.clone(),
            _ => format!("$L{}", self.register),
        }
    }
}

/// `IntAnnotation.getShortInteger` for `int` and `long`: hexadecimal for repetitive values such as
/// `0xffff`, else decimal.
pub fn short_integer<T: std::fmt::LowerHex + std::fmt::Display>(value: T) -> String {
    let base16 = format!("{value:x}");
    let base10 = value.to_string();
    let unique = base16.bytes().collect::<HashSet<u8>>().len();
    if unique <= 3 && base16.len() - unique >= 3 && base10.len() > base16.len() {
        format!("0x{base16}")
    } else {
        base10
    }
}

#[cfg(test)]
mod tests {
    use super::short_integer;

    #[test]
    fn shortens_repetitive_integers() {
        assert_eq!(short_integer(0x0fff_ffff), "0xfffffff");
        assert_eq!(short_integer(65535), "0xffff");
        assert_eq!(short_integer(-1), "-1");
        assert_eq!(short_integer(1234), "1234");
        assert_eq!(short_integer(0x1_0000_0000_i64), "0x100000000");
    }
}
