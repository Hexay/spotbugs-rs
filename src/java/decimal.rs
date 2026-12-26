//! Port of `FloatingDecimal.BinaryToASCIIBuffer.dtoa` from before JDK 19, which does not always
//! find the shortest digits.

use std::cmp::Ordering;

/// A binary floating point number `fraction * 2^(exponent - 52)` with a 53 bit fraction whose top
/// bit is set.
pub struct Binary {
    pub exponent: i32,
    pub fraction: u64,
    /// How many of the 53 bits the original format can hold.
    pub precision: i32,
}

const FRACTION_BITS: i32 = 52;

/// How many digits of a number are meaningless if its lowest bits are, by their count.
const INSIGNIFICANT_DIGITS: [u32; 64] = [
    0, 0, 0, 0, 1, 1, 1, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 5, 5, 5, 6, 6, 6, 6, 7, 7, 7, 8, 8, 8, 9, 9,
    9, 9, 10, 10, 10, 11, 11, 11, 12, 12, 12, 12, 13, 13, 13, 14, 14, 14, 15, 15, 15, 15, 16, 16,
    16, 17, 17, 17, 18, 18, 18, 19,
];

/// Decimal digits and the exponent of the first one.
pub fn digits(value: &Binary) -> (String, i32) {
    let Binary { exponent, fraction, precision } = *value;
    let trailing_zeros = fraction.trailing_zeros() as i32;
    let used_bits = FRACTION_BITS + 1 - trailing_zeros;
    let fractional_bits = (used_bits - exponent - 1).max(0);
    if fractional_bits == 0 && exponent <= 62 {
        return integer_digits(value);
    }

    let mut decimal_exponent = estimate_decimal_exponent(fraction, exponent);
    let b5 = (-decimal_exponent).max(0);
    let s5 = decimal_exponent.max(0);
    let mut b2 = b5 + fractional_bits + exponent;
    let mut s2 = s5 + fractional_bits;
    let mut m2 = b2 - precision;
    b2 -= used_bits - 1;
    let common = b2.min(s2);
    b2 -= common;
    s2 -= common;
    m2 -= common;
    if used_bits == 1 {
        m2 -= 1;
    }
    if m2 < 0 {
        b2 -= m2;
        s2 -= m2;
        m2 = 0;
    }
    let bits = (used_bits + b2 + bits_of_power_of_5(b5)).max(s2 + 1 + bits_of_power_of_5(s5 + 1));

    let b = Natural::new(fraction >> trailing_zeros, b5, b2);
    let s = Natural::new(1, s5, s2);
    let m = Natural::new(1, b5, m2);
    let mut next_digit: Box<dyn FnMut() -> Step> = if bits < 64 {
        let mut fast = Fast { b: b.low(), s: s.low(), m: m.low(), is_int: bits < 32 };
        Box::new(move || fast.next_digit())
    } else {
        let mut exact = Exact { b, tens: s.clone().times(10), s, m };
        Box::new(move || exact.next_digit())
    };

    let mut digits: Vec<u8> = Vec::new();
    let (first, mut low, mut high, mut half) = next_digit();
    if first == 0 && !high {
        decimal_exponent -= 1;
    } else {
        digits.push(first);
    }
    // Numbers in scientific notation always get a second digit.
    if !(-3..8).contains(&decimal_exponent) {
        low = false;
        high = false;
    }
    while !low && !high {
        let digit;
        (digit, low, high, half) = next_digit();
        digits.push(digit);
    }
    let is_odd = digits.last().is_some_and(|digit| digit % 2 != 0);
    let rounds_up = high && (!low || half == Ordering::Greater || half == Ordering::Equal && is_odd);
    if rounds_up && round_up(&mut digits) {
        decimal_exponent += 1;
    }
    (digits.iter().map(|digit| char::from(b'0' + digit)).collect(), decimal_exponent)
}

/// A digit, whether stopping there or rounding it up is precise enough, and how the remainder
/// compares to one half.
type Step = (u8, bool, bool, Ordering);

struct Exact {
    b: Natural,
    s: Natural,
    m: Natural,
    tens: Natural,
}

impl Exact {
    fn next_digit(&mut self) -> Step {
        let mut digit = 0;
        while self.b.cmp(&self.s) != Ordering::Less {
            self.b.subtract(&self.s);
            digit += 1;
        }
        self.b = std::mem::take(&mut self.b).times(10);
        self.m = std::mem::take(&mut self.m).times(10);
        let low = self.b.cmp(&self.m) == Ordering::Less;
        let high = self.b.clone().plus(&self.m).cmp(&self.tens) != Ordering::Less;
        (digit, low, high, self.b.clone().times(2).cmp(&self.tens))
    }
}

/// Overflows like the `int` and `long` arithmetic of the original, which changes some digits.
struct Fast {
    b: i64,
    s: i64,
    m: i64,
    is_int: bool,
}

impl Fast {
    fn next_digit(&mut self) -> Step {
        let is_int = self.is_int;
        let wrap = |value: i64| if is_int { i64::from(value as i32) } else { value };
        let digit = (self.b / self.s) as u8;
        self.b = wrap((self.b % self.s).wrapping_mul(10));
        self.m = wrap(self.m.wrapping_mul(10));
        let tens = wrap(self.s.wrapping_mul(10));
        let has_overflowed = self.m <= 0;
        let low = has_overflowed || self.b < self.m;
        let high = has_overflowed || wrap(self.b.wrapping_add(self.m)) > tens;
        (digit, low, high, wrap(self.b.wrapping_mul(2).wrapping_sub(tens)).cmp(&0))
    }
}

fn integer_digits(value: &Binary) -> (String, i32) {
    let Binary { exponent, fraction, precision } = *value;
    let shift = exponent - FRACTION_BITS;
    let mut integer = if shift >= 0 { fraction << shift } else { fraction >> -shift };
    let unused = usize::try_from(exponent - precision - 1).unwrap_or(0);
    let dropped = INSIGNIFICANT_DIGITS[unused];
    if dropped > 0 {
        let power = 10u64.pow(dropped);
        let residue = integer % power;
        integer = integer / power + u64::from(residue >= power / 2);
    }
    let digits = integer.to_string();
    let decimal_exponent = digits.len() as i32 - 1 + dropped as i32;
    let significant = digits.trim_end_matches('0');
    (significant.to_owned(), decimal_exponent)
}

/// May be one too high.
fn estimate_decimal_exponent(fraction: u64, exponent: i32) -> i32 {
    let mantissa = fraction as f64 / (1u64 << FRACTION_BITS) as f64;
    let logarithm =
        (mantissa - 1.5) * 0.289529654 + 0.176091259 + f64::from(exponent) * 0.301029995663981;
    logarithm.floor() as i32
}

fn bits_of_power_of_5(power: i32) -> i32 {
    match u32::try_from(power).ok().and_then(|power| 5u64.checked_pow(power)) {
        Some(value) => 64 - value.leading_zeros() as i32,
        None => power * 3,
    }
}

/// Tells whether the number got another digit in front.
fn round_up(digits: &mut [u8]) -> bool {
    for digit in digits.iter_mut().rev() {
        if *digit < 9 {
            *digit += 1;
            return false;
        }
        *digit = 0;
    }
    digits[0] = 1;
    true
}

/// An arbitrarily large natural number, lowest word first and without leading zeros.
#[derive(Clone, Default)]
struct Natural(Vec<u32>);

impl Natural {
    /// `factor * 5^power_of_5 * 2^power_of_2`
    fn new(factor: u64, power_of_5: i32, power_of_2: i32) -> Self {
        let mut number = Self(vec![factor as u32, (factor >> 32) as u32]);
        number.trim();
        for _ in 0..power_of_5 {
            number = number.times(5);
        }
        number = number.times(1 << (power_of_2 % 32));
        number.0.splice(0..0, vec![0; power_of_2 as usize / 32]);
        number
    }

    fn low(&self) -> i64 {
        let word = |i: usize| u64::from(self.0.get(i).copied().unwrap_or(0));
        (word(1) << 32 | word(0)) as i64
    }

    fn times(mut self, factor: u32) -> Self {
        let mut carry = 0;
        for word in &mut self.0 {
            let product = u64::from(*word) * u64::from(factor) + carry;
            *word = product as u32;
            carry = product >> 32;
        }
        self.0.push(carry as u32);
        self.trim();
        self
    }

    fn plus(mut self, other: &Self) -> Self {
        self.0.resize(self.0.len().max(other.0.len()) + 1, 0);
        let mut carry = 0;
        for (i, word) in self.0.iter_mut().enumerate() {
            let sum = u64::from(*word) + u64::from(other.0.get(i).copied().unwrap_or(0)) + carry;
            *word = sum as u32;
            carry = sum >> 32;
        }
        self.trim();
        self
    }

    /// `other` must not be larger.
    fn subtract(&mut self, other: &Self) {
        let mut borrow = 0;
        for (i, word) in self.0.iter_mut().enumerate() {
            let subtrahend = i64::from(other.0.get(i).copied().unwrap_or(0)) + borrow;
            let difference = i64::from(*word) - subtrahend;
            *word = difference as u32;
            borrow = i64::from(difference < 0);
        }
        self.trim();
    }

    fn cmp(&self, other: &Self) -> Ordering {
        let by_length = self.0.len().cmp(&other.0.len());
        by_length.then_with(|| self.0.iter().rev().cmp(other.0.iter().rev()))
    }

    fn trim(&mut self) {
        while self.0.last() == Some(&0) {
            self.0.pop();
        }
    }
}
