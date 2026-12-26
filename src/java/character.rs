//! `java.lang.Character` of JDK 11, which knows Unicode 10.

use std::sync::OnceLock;

/// Made by `tests/oracle_java/Characters.java`.
const RUNS: &str = include_str!("../../resources/characters.txt");
const TYPE_SHIFT: u32 = 7;

const LOWERCASE: u16 = 1;
const UPPERCASE: u16 = 1 << 1;
const ALPHABETIC: u16 = 1 << 2;
const IDEOGRAPHIC: u16 = 1 << 3;
const MIRRORED: u16 = 1 << 4;
const IDENTIFIER_START: u16 = 1 << 5;
const IDENTIFIER_PART: u16 = 1 << 6;

/// The short names of the values of `getType`, of which 17 is not used.
const TYPE_NAMES: [&str; 31] = [
    "Cn", "Lu", "Ll", "Lt", "Lm", "Lo", "Mn", "Me", "Mc", "Nd", "Nl", "No", "Zs", "Zl", "Zp", "Cc",
    "Cf", "", "Co", "Cs", "Pd", "Ps", "Pe", "Pc", "Po", "Sm", "Sc", "Sk", "So", "Pi", "Pf",
];

/// Types of characters, one bit for each.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Types(u32);

impl Types {
    /// Those whose names start with one of these, or nothing if there are none.
    pub fn named(prefixes: &[&str]) -> Option<Self> {
        let is_wanted = |name: &str| prefixes.iter().any(|prefix| name.starts_with(prefix));
        let named = TYPE_NAMES.iter().enumerate().filter(|(_, name)| is_wanted(name));
        let bits = named.fold(0, |bits, (index, _)| bits | 1 << index);
        (bits != 0).then_some(Self(bits))
    }

    pub fn contain(self, ch: u32) -> bool {
        self.0 >> type_of(ch) & 1 != 0
    }
}

fn runs() -> &'static [(u32, u16)] {
    static PARSED: OnceLock<Vec<(u32, u16)>> = OnceLock::new();
    PARSED.get_or_init(|| {
        let parse = |line: &str| {
            let (start, entry) = line.split_once(' ')?;
            Some((u32::from_str_radix(start, 16).ok()?, u16::from_str_radix(entry, 16).ok()?))
        };
        RUNS.lines().filter_map(parse).collect()
    })
}

fn entry(ch: u32) -> u16 {
    let runs = runs();
    let after = runs.partition_point(|(start, _)| *start <= ch);
    runs[after - 1].1
}

fn has(ch: u32, flag: u16) -> bool {
    entry(ch) & flag != 0
}

/// `getType`
pub fn type_of(ch: u32) -> u32 {
    u32::from(entry(ch)) >> TYPE_SHIFT
}

fn is_type(ch: u32, names: &[&str]) -> bool {
    names.contains(&TYPE_NAMES[type_of(ch) as usize])
}

pub fn is_lower_case(ch: u32) -> bool {
    has(ch, LOWERCASE)
}

pub fn is_upper_case(ch: u32) -> bool {
    has(ch, UPPERCASE)
}

pub fn is_title_case(ch: u32) -> bool {
    is_type(ch, &["Lt"])
}

pub fn is_alphabetic(ch: u32) -> bool {
    has(ch, ALPHABETIC)
}

pub fn is_ideographic(ch: u32) -> bool {
    has(ch, IDEOGRAPHIC)
}

pub fn is_mirrored(ch: u32) -> bool {
    has(ch, MIRRORED)
}

pub fn is_defined(ch: u32) -> bool {
    !is_type(ch, &["Cn"])
}

pub fn is_digit(ch: u32) -> bool {
    is_type(ch, &["Nd"])
}

pub fn is_letter(ch: u32) -> bool {
    is_type(ch, &["Lu", "Ll", "Lt", "Lm", "Lo"])
}

pub fn is_letter_or_digit(ch: u32) -> bool {
    is_letter(ch) || is_digit(ch)
}

pub fn is_space_char(ch: u32) -> bool {
    is_type(ch, &["Zs", "Zl", "Zp"])
}

pub fn is_whitespace(ch: u32) -> bool {
    let is_non_breaking = matches!(ch, 0xa0 | 0x2007 | 0x202f);
    matches!(ch, 0x09..=0x0d | 0x1c..=0x1f) || is_space_char(ch) && !is_non_breaking
}

pub fn is_iso_control(ch: u32) -> bool {
    matches!(ch, 0..=0x1f | 0x7f..=0x9f)
}

pub fn is_identifier_ignorable(ch: u32) -> bool {
    matches!(ch, 0..=0x08 | 0x0e..=0x1b | 0x7f..=0x9f) || is_type(ch, &["Cf"])
}

pub fn is_java_identifier_start(ch: u32) -> bool {
    is_letter(ch) || is_type(ch, &["Nl", "Sc", "Pc"])
}

pub fn is_java_identifier_part(ch: u32) -> bool {
    is_java_identifier_start(ch)
        || is_type(ch, &["Nd", "Mc", "Mn"])
        || is_identifier_ignorable(ch)
}

pub fn is_unicode_identifier_start(ch: u32) -> bool {
    has(ch, IDENTIFIER_START)
}

pub fn is_unicode_identifier_part(ch: u32) -> bool {
    has(ch, IDENTIFIER_PART)
}

pub fn to_upper_case(ch: u32) -> u32 {
    match ch {
        // Greek letters with a small iota below: Rust only knows their full mapping to two letters.
        0x1f80..=0x1f87 | 0x1f90..=0x1f97 | 0x1fa0..=0x1fa7 => ch + 8,
        0x1fb3 | 0x1fc3 | 0x1ff3 => ch + 9,
        _ => changed_case(ch, |ch| single(ch.to_uppercase())),
    }
}

pub fn to_lower_case(ch: u32) -> u32 {
    const CAPITAL_I_WITH_DOT: u32 = 0x130;
    match ch {
        CAPITAL_I_WITH_DOT => 'i'.into(),
        _ => changed_case(ch, |ch| single(ch.to_lowercase())),
    }
}

fn single(mut changed: impl Iterator<Item = char>) -> Option<char> {
    let first = changed.next()?;
    changed.next().is_none().then_some(first)
}

/// Pairs of letters that newer versions of Unicode have do not count.
fn changed_case(ch: u32, change: impl Fn(char) -> Option<char>) -> u32 {
    let changed = char::from_u32(ch).and_then(change).map(u32::from);
    changed.filter(|changed| is_defined(ch) && is_defined(*changed)).unwrap_or(ch)
}
