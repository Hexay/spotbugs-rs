//! `java.util.regex` of JDK 11: what it matches, and what it says about malformed patterns.

mod choices;
mod classes;
mod escapes;
mod groups;
mod looking;
mod matching;
mod names;
mod nodes;
mod pattern;
mod quoting;
mod repeating;
mod scanner;
mod sequences;
mod sets;
mod study;

use super::LINE_END;
pub use pattern::{CompileError, Groups, Pattern, Subject, TooLong};

pub const UNIX_LINES: i32 = 0x01;
pub const CASE_INSENSITIVE: i32 = 0x02;
pub const COMMENTS: i32 = 0x04;
pub const MULTILINE: i32 = 0x08;
pub const LITERAL: i32 = 0x10;
pub const DOTALL: i32 = 0x20;
pub const UNICODE_CASE: i32 = 0x40;
pub const CANON_EQ: i32 = 0x80;
const UNICODE_CHARACTER_CLASS: i32 = 0x100;
const ALL_FLAGS: i32 = 0x1ff;

/// The message of the `IllegalArgumentException` thrown by `Pattern.compile`, without the line
/// that marks the position.
// TODO: normalize the pattern if CANON_EQ is set.
pub fn syntax_error(pattern: &str, flags: i32) -> Option<String> {
    match Pattern::compile(pattern, flags) {
        Err(CompileError::Syntax(message)) if flags & !ALL_FLAGS != 0 => Some(message),
        Err(CompileError::Syntax(message)) => Some(format!("{message}{LINE_END}{pattern}")),
        Ok(_) | Err(CompileError::Unsupported) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn first_line(pattern: &str) -> Option<String> {
        let message = syntax_error(pattern, 0)?;
        message.lines().next().map(String::from)
    }

    #[test]
    fn accepts_valid_patterns() {
        let valid = [
            "a|b", "(?i)x*+", "[a-z&&[^b]]", "\\Q[(\\E", "(?<n>a)\\k<n>", "\\p{javaLowerCase}",
            "\\p{IsLatin}", "\\p{InGreek}", "(?<=a{1,3})b", "]", "}", "a{2,}?", "[]a]", "\\x{1F600}",
        ];
        for pattern in valid {
            assert_eq!(first_line(pattern), None, "{pattern}");
        }
    }

    #[test]
    fn names_the_position() {
        let invalid = [
            ("(", "Unclosed group near index 1"),
            (")", "Unmatched closing ')'"),
            ("a)", "Unmatched closing ')' near index 0"),
            ("[", "Unclosed character class near index 0"),
            ("*", "Dangling meta character '*' near index 0"),
            ("{", "Illegal repetition"),
            ("a{1", "Unclosed counted closure near index 3"),
            ("\\", "Unexpected internal error near index 1"),
            ("[b-a]", "Illegal character range near index 3"),
            ("\\p{Foo}", "Unknown character property name {In/IsFoo} near index 6"),
            ("(?<=(a|b)+)c", "Look-behind group does not have an obvious maximum length near index 9"),
        ];
        for (pattern, message) in invalid {
            assert_eq!(first_line(pattern).as_deref(), Some(message), "{pattern}");
        }
    }
}
