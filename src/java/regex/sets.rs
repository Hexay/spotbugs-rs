//! Sets of characters: `CharPredicates` and those of `Pattern`.

use std::rc::Rc;

use super::nodes::{Case, CharSet};
use crate::java::character::{self as unicode, Types};

/// `ASCII.isSpace`
pub fn is_space(ch: u32) -> bool {
    matches!(ch, 0x09..=0x0d | 0x20)
}

fn ascii(ch: u32) -> Option<char> {
    char::from_u32(ch).filter(char::is_ascii)
}

pub fn set(is_member: impl Fn(u32) -> bool + 'static) -> CharSet {
    Rc::new(is_member)
}

pub fn union(a: CharSet, b: CharSet) -> CharSet {
    set(move |ch| a(ch) || b(ch))
}

pub fn intersection(a: CharSet, b: CharSet) -> CharSet {
    set(move |ch| a(ch) && b(ch))
}

pub fn negated(a: CharSet) -> CharSet {
    set(move |ch| !a(ch))
}

/// Negates the set if that is asked for.
pub fn unless(is_negated: bool, a: CharSet) -> CharSet {
    if is_negated { negated(a) } else { a }
}

impl Case {
    pub fn fold(self, ch: u32) -> u32 {
        match self {
            Self::Exact => ch,
            Self::Ascii => ascii(ch).map_or(ch, |ch| ch.to_ascii_lowercase().into()),
            Self::Unicode => unicode::to_lower_case(unicode::to_upper_case(ch)),
        }
    }

    /// `single`
    pub fn single(self, wanted: u32) -> CharSet {
        let folded = self.fold(wanted);
        if self == Self::Unicode && unicode::to_upper_case(wanted) == folded {
            return set(move |ch| ch == wanted);
        }
        set(move |ch| self.fold(ch) == folded || ch == folded)
    }

    /// `Range`, `CIRange` and `CIRangeU`
    pub fn range(self, first: u32, last: u32) -> CharSet {
        let has = move |ch: u32| (first..=last).contains(&ch);
        match self {
            Self::Exact => set(has),
            Self::Ascii => set(move |ch| {
                let is_changed = |ch: char| {
                    has(ch.to_ascii_uppercase().into()) || has(ch.to_ascii_lowercase().into())
                };
                has(ch) || ascii(ch).is_some_and(is_changed)
            }),
            Self::Unicode => set(move |ch| {
                let upper = unicode::to_upper_case(ch);
                has(ch) || has(upper) || has(unicode::to_lower_case(upper))
            }),
        }
    }
}

/// `VertWS`
pub fn vertical_space() -> CharSet {
    set(|ch| matches!(ch, 0x0a..=0x0d | 0x85 | 0x2028 | 0x2029))
}

/// `HorizWS`
pub fn horizontal_space() -> CharSet {
    set(|ch| matches!(ch, 0x09 | 0x20 | 0xa0 | 0x1680 | 0x180e | 0x2000..=0x200a | 0x202f | 0x205f | 0x3000))
}

/// `\d`, `\s` and `\w`, given as lower case letters.
pub fn predefined(letter: char, is_unicode: bool) -> CharSet {
    match (letter, is_unicode) {
        ('d', false) => set(|ch| ascii(ch).is_some_and(|ch| ch.is_ascii_digit())),
        ('d', true) => set(unicode::is_digit),
        ('s', false) => set(is_space),
        ('s', true) => set(is_white_space),
        (_, false) => {
            set(|ch| ascii(ch).is_some_and(|ch| ch.is_ascii_alphanumeric() || ch == '_'))
        }
        (_, true) => set(is_word),
    }
}

fn types(prefixes: &[&str]) -> CharSet {
    let types = Types::named(prefixes);
    set(move |ch| types.is_some_and(|types| types.contain(ch)))
}

fn is_white_space(ch: u32) -> bool {
    matches!(ch, 0x09..=0x0d | 0x85) || unicode::is_space_char(ch)
}

fn is_join_control(ch: u32) -> bool {
    matches!(ch, 0x200c | 0x200d)
}

/// `CharPredicates.WORD`
pub fn is_word(ch: u32) -> bool {
    let others = Types::named(&["M", "Nd", "Pc"]);
    unicode::is_alphabetic(ch) || others.is_some_and(|t| t.contain(ch)) || is_join_control(ch)
}

fn is_blank(ch: u32) -> bool {
    ch == 0x09 || Types::named(&["Zs"]).is_some_and(|types| types.contain(ch))
}

fn is_hex_digit(ch: u32) -> bool {
    let is_wide = matches!(ch, 0xff10..=0xff19 | 0xff21..=0xff26 | 0xff41..=0xff46);
    unicode::is_digit(ch) || ascii(ch).is_some_and(|ch| ch.is_ascii_hexdigit()) || is_wide
}

/// `forPOSIXName`
pub fn posix(name: &str) -> Option<CharSet> {
    const INVISIBLE: [&str; 4] = ["Z", "Cc", "Cs", "Cn"];
    Some(match name.to_uppercase().as_str() {
        "ALPHA" => set(unicode::is_alphabetic),
        "LOWER" => set(unicode::is_lower_case),
        "UPPER" => set(unicode::is_upper_case),
        "SPACE" => set(is_white_space),
        "PUNCT" => types(&["P"]),
        "XDIGIT" => set(is_hex_digit),
        "ALNUM" => set(|ch| unicode::is_alphabetic(ch) || unicode::is_digit(ch)),
        "CNTRL" => types(&["Cc"]),
        "DIGIT" => set(unicode::is_digit),
        "BLANK" => set(is_blank),
        "GRAPH" => negated(types(&INVISIBLE)),
        "PRINT" => intersection(
            union(negated(types(&INVISIBLE)), set(is_blank)),
            negated(types(&["Cc"])),
        ),
        _ => return None,
    })
}

/// `forUnicodeProperty`
pub fn binary(name: &str) -> Option<CharSet> {
    Some(match name.to_uppercase().as_str() {
        "ALPHABETIC" => set(unicode::is_alphabetic),
        "ASSIGNED" => set(unicode::is_defined),
        "CONTROL" => types(&["Cc"]),
        "HEXDIGIT" | "HEX_DIGIT" => set(is_hex_digit),
        "IDEOGRAPHIC" => set(unicode::is_ideographic),
        "JOINCONTROL" | "JOIN_CONTROL" => set(is_join_control),
        "LETTER" => set(unicode::is_letter),
        "LOWERCASE" => set(unicode::is_lower_case),
        "NONCHARACTERCODEPOINT" | "NONCHARACTER_CODE_POINT" => {
            set(|ch| ch & 0xfffe == 0xfffe || (0xfdd0..=0xfdef).contains(&ch))
        }
        "TITLECASE" => set(unicode::is_title_case),
        "PUNCTUATION" => types(&["P"]),
        "UPPERCASE" => set(unicode::is_upper_case),
        "WHITESPACE" | "WHITE_SPACE" => set(is_white_space),
        "WORD" => set(is_word),
        _ => return posix(name),
    })
}

/// `forProperty`
pub fn property(name: &str) -> Option<CharSet> {
    let is = |is_member: fn(&char) -> bool| set(move |ch| ascii(ch).is_some_and(|ch| is_member(&ch)));
    Some(match name {
        "" => return None,
        "LC" => types(&["Lu", "Ll", "Lt"]),
        "LD" => types(&["L", "Nd"]),
        "L1" => set(|ch| ch <= 0xff),
        "all" => set(|_| true),
        "ASCII" => is(char::is_ascii),
        "Alnum" => is(char::is_ascii_alphanumeric),
        "Alpha" => is(char::is_ascii_alphabetic),
        "Blank" => set(|ch| matches!(ch, 0x09 | 0x20)),
        "Cntrl" => is(char::is_ascii_control),
        "Digit" => is(char::is_ascii_digit),
        "Graph" => is(char::is_ascii_graphic),
        "Lower" => is(char::is_ascii_lowercase),
        "Print" => set(|ch| (0x20..=0x7e).contains(&ch)),
        "Punct" => is(char::is_ascii_punctuation),
        "Space" => set(is_space),
        "Upper" => is(char::is_ascii_uppercase),
        "XDigit" => is(char::is_ascii_hexdigit),
        _ => match name.strip_prefix("java") {
            Some(method) => set(java_method(method)?),
            None => {
                Types::named(&[name])?;
                types(&[name])
            }
        },
    })
}

/// The method of `Character` that a property is named after.
fn java_method(name: &str) -> Option<fn(u32) -> bool> {
    Some(match name {
        "LowerCase" => unicode::is_lower_case,
        "UpperCase" => unicode::is_upper_case,
        "Alphabetic" => unicode::is_alphabetic,
        "Ideographic" => unicode::is_ideographic,
        "TitleCase" => unicode::is_title_case,
        "Digit" => unicode::is_digit,
        "Defined" => unicode::is_defined,
        "Letter" => unicode::is_letter,
        "LetterOrDigit" => unicode::is_letter_or_digit,
        "JavaIdentifierStart" => unicode::is_java_identifier_start,
        "JavaIdentifierPart" => unicode::is_java_identifier_part,
        "UnicodeIdentifierStart" => unicode::is_unicode_identifier_start,
        "UnicodeIdentifierPart" => unicode::is_unicode_identifier_part,
        "IdentifierIgnorable" => unicode::is_identifier_ignorable,
        "SpaceChar" => unicode::is_space_char,
        "Whitespace" => unicode::is_whitespace,
        "ISOControl" => unicode::is_iso_control,
        "Mirrored" => unicode::is_mirrored,
        _ => return None,
    })
}
