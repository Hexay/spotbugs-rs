//! Port of `LongRangeSet` and what goes with it: the numbers that a variable can have, cut at
//! every number it is compared with.

use crate::cfg::Instruction;
use crate::classfile::instructions::op;

/// First and last number.
pub type Range = (i64, i64);

pub struct Domain {
    pub signature: &'static str,
    all: Range,
}

const DOMAINS: [Domain; 6] = [
    Domain { signature: "Z", all: (0, 1) },
    Domain { signature: "B", all: (i8::MIN as i64, i8::MAX as i64) },
    Domain { signature: "S", all: (i16::MIN as i64, i16::MAX as i64) },
    Domain { signature: "I", all: (i32::MIN as i64, i32::MAX as i64) },
    Domain { signature: "J", all: (i64::MIN, i64::MAX) },
    Domain { signature: "C", all: (0, u16::MAX as i64) },
];

impl Domain {
    pub fn of(signature: &str) -> Option<&'static Self> {
        DOMAINS.iter().find(|domain| domain.signature == signature)
    }

    /// The first and last number of the type, and the numbers just outside.
    pub fn is_border(&self, number: i64) -> bool {
        let (min, max) = self.all;
        [Some(min), min.checked_sub(1), Some(max), max.checked_add(1)].contains(&Some(number))
    }

    /// Whether a comparison gives the same for every number of the type.
    pub fn is_decided_by(&self, matching: &[Range]) -> bool {
        match matching {
            [] => true,
            [(from, to)] => *from <= self.all.0 && *to >= self.all.1,
            _ => false,
        }
    }

    fn clamp(&self, from: i64, to: i64) -> Option<Range> {
        let (from, to) = (from.max(self.all.0), to.min(self.all.1));
        (from <= to).then_some((from, to))
    }

    /// The numbers for which a comparison with `number` holds.
    fn matching(&self, comparison: Comparison, number: i64) -> Vec<Range> {
        let (min, max) = self.all;
        let less = || number.checked_sub(1).and_then(|last| self.clamp(min, last));
        let greater = || number.checked_add(1).and_then(|first| self.clamp(first, max));
        match comparison {
            Comparison::Equal => self.clamp(number, number).into_iter().collect(),
            // Below the smallest number the original keeps the range too large.
            Comparison::NotEqual => {
                less().into_iter().chain((number < max).then(|| (number + 1, max))).collect()
            }
            Comparison::Less => less().into_iter().collect(),
            Comparison::GreaterOrEqual => self.clamp(number, max).into_iter().collect(),
            Comparison::Greater => greater().into_iter().collect(),
            Comparison::LessOrEqual => self.clamp(min, number).into_iter().collect(),
        }
    }
}

/// All numbers of a type in adjacent ranges.
pub struct SplitRanges {
    pub domain: &'static Domain,
    pub ranges: Vec<Range>,
}

impl SplitRanges {
    pub fn new(domain: &'static Domain) -> Self {
        Self { domain, ranges: vec![domain.all] }
    }

    /// Cuts where the result of the comparison changes, and returns where it holds.
    pub fn compare(&mut self, comparison: Comparison, number: i64) -> Vec<Range> {
        use Comparison::{Equal, GreaterOrEqual, Less, NotEqual};
        if !matches!(comparison, GreaterOrEqual | Less) {
            self.split_after(number);
        }
        if matches!(comparison, Equal | NotEqual | GreaterOrEqual | Less) {
            if let Some(last) = number.checked_sub(1) {
                self.split_after(last);
            }
        }
        self.domain.matching(comparison, number)
    }

    fn split_after(&mut self, number: i64) {
        let is_cut = |(from, to): &Range| *from <= number && number < *to;
        if let Some(index) = self.ranges.iter().position(is_cut) {
            let end = std::mem::replace(&mut self.ranges[index].1, number);
            self.ranges.insert(index + 1, (number + 1, end));
        }
    }
}

pub fn intersects(ranges: &[Range], other: Range) -> bool {
    ranges.iter().any(|range| range.0 <= other.1 && other.0 <= range.1)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Comparison {
    Equal,
    NotEqual,
    Less,
    GreaterOrEqual,
    Greater,
    LessOrEqual,
}

impl Comparison {
    /// `None` for comparisons of references.
    pub fn of(jump: &Instruction) -> Option<Self> {
        let index = match jump.opcode {
            opcode @ op::IFEQ..=op::IFLE => opcode - op::IFEQ,
            opcode @ op::IF_ICMPEQ..=op::IF_ICMPLE => opcode - op::IF_ICMPEQ,
            _ => return None,
        };
        let in_order = [
            Self::Equal,
            Self::NotEqual,
            Self::Less,
            Self::GreaterOrEqual,
            Self::Greater,
            Self::LessOrEqual,
        ];
        in_order.get(usize::from(index)).copied()
    }

    /// With the operands the other way round.
    pub fn swapped(self) -> Self {
        match self {
            Self::Less => Self::Greater,
            Self::GreaterOrEqual => Self::LessOrEqual,
            Self::Greater => Self::Less,
            Self::LessOrEqual => Self::GreaterOrEqual,
            Self::Equal | Self::NotEqual => self,
        }
    }

    pub fn negated(self) -> Self {
        match self {
            Self::Equal => Self::NotEqual,
            Self::NotEqual => Self::Equal,
            Self::Less => Self::GreaterOrEqual,
            Self::GreaterOrEqual => Self::Less,
            Self::Greater => Self::LessOrEqual,
            Self::LessOrEqual => Self::Greater,
        }
    }

    /// Such as `>= 5`, or `== false` in place of `!= true`.
    pub fn describe(self, domain: &Domain, number: i64) -> String {
        let this = match self {
            Self::NotEqual if domain.signature == "Z" => {
                return format!("== {}", number == 0);
            }
            Self::Equal => "==",
            Self::NotEqual => "!=",
            Self::Less => "<",
            Self::GreaterOrEqual => ">=",
            Self::Greater => ">",
            Self::LessOrEqual => "<=",
        };
        format!("{this} {}", describe_number(domain.signature, number))
    }
}

fn describe_number(signature: &str, number: i64) -> String {
    let printable = u8::try_from(number).ok().filter(|byte| (32..128).contains(byte));
    match (signature, printable.map(char::from)) {
        ("Z", _) => return (number != 0).to_string(),
        ("C", Some(quoted @ ('\'' | '\\'))) => return format!("'\\{quoted}'"),
        ("C", Some(letter)) => return format!("'{letter}'"),
        ("I", Some(letter)) => return format!("{number} ('{letter}')"),
        ("C", None) => {
            let escaped = [(8, 'b'), (9, 't'), (10, 'n'), (13, 'r')];
            if let Some((_, letter)) = escaped.iter().find(|(code, _)| *code == number) {
                return format!("'\\{letter}'");
            }
        }
        _ => {}
    }
    match number {
        i64::MIN => return "Long.MIN_VALUE".to_owned(),
        i64::MAX => return "Long.MAX_VALUE".to_owned(),
        _ => {}
    }
    let suffix = if i32::try_from(number).is_ok() { "" } else { "L" };
    match number {
        129.. => format!("{number}{suffix} (0x{number:x}{suffix})"),
        _ => format!("{number}{suffix}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cuts_at_compared_numbers() {
        let mut chars = SplitRanges::new(Domain::of("C").unwrap());
        assert_eq!(chars.compare(Comparison::Greater, 10), [(11, 65535)]);
        assert_eq!(chars.compare(Comparison::Equal, 0), [(0, 0)]);
        assert_eq!(chars.compare(Comparison::Less, 0), []);
        assert_eq!(chars.ranges, [(0, 0), (1, 10), (11, 65535)]);
        assert_eq!(chars.compare(Comparison::NotEqual, -5), [(-4, 65535)]);
        let mut longs = SplitRanges::new(Domain::of("J").unwrap());
        assert_eq!(longs.compare(Comparison::GreaterOrEqual, i64::MIN), [(i64::MIN, i64::MAX)]);
        assert_eq!(longs.ranges.len(), 1);
    }

    #[test]
    fn describes_numbers() {
        assert_eq!(describe_number("C", 39), "'\\''");
        assert_eq!(describe_number("I", 65), "65 ('A')");
        assert_eq!(describe_number("I", 128), "128");
        assert_eq!(describe_number("J", 1 << 32), "4294967296L (0x100000000L)");
        assert_eq!(describe_number("Z", 7), "true");
        let boolean = Domain::of("Z").unwrap();
        assert_eq!(Comparison::NotEqual.describe(boolean, 1), "== false");
        assert_eq!(Comparison::NotEqual.describe(boolean, 0), "== true");
    }
}
