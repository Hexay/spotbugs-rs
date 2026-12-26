//! `Float.toString` and `Double.toString`.

use super::decimal::{digits, Binary};
use super::version::prints_shortest_numbers;

pub fn float_to_string(value: f32) -> String {
    let bits = value.to_bits();
    format(value.into(), (bits >> 23 & 0xff) as i32 - 127, u64::from(bits & 0x7f_ffff) << 29, 24)
}

pub fn double_to_string(value: f64) -> String {
    let bits = value.to_bits();
    format(value, (bits >> 52 & 0x7ff) as i32 - 1023, bits & ((1 << 52) - 1), 53)
}

/// `new BigDecimal(value).toString()` for finite numbers.
pub fn exact_decimal(value: f64) -> String {
    if value == 0.0 {
        return "0".to_owned();
    }
    let bits = value.to_bits();
    let (exponent, fraction) = ((bits >> 52 & 0x7ff) as i32, bits & ((1 << 52) - 1));
    let (exponent, fraction) =
        if exponent == 0 { (1, fraction) } else { (exponent, fraction | 1 << 52) };
    let scale = (1075 - exponent - fraction.trailing_zeros() as i32).max(0) as usize;
    let plain = format!("{value:.scale$}");
    let digits = plain.trim_start_matches(['-', '0', '.']).replace('.', "").len();
    if scale as i32 - digits as i32 <= 5 {
        return plain;
    }
    format!("{value:.*E}", digits - 1)
}

/// The fraction is that of a double without the leading bit.
fn format(value: f64, exponent: i32, fraction: u64, precision: i32) -> String {
    if value.is_nan() {
        return "NaN".to_owned();
    }
    let sign = if value.is_sign_negative() { "-" } else { "" };
    if value.is_infinite() {
        return format!("{sign}Infinity");
    }
    if value == 0.0 {
        return format!("{sign}0.0");
    }
    let (digits, exponent) = if prints_shortest_numbers() {
        let is_float = precision == 24;
        shortest_digits(value.abs(), is_float)
    } else {
        old_digits(exponent, fraction, precision)
    };
    let or_zero = |digits: &str| if digits.is_empty() { "0".to_owned() } else { digits.to_owned() };
    match exponent {
        -3..=-1 => format!("{sign}0.{}{digits}", "0".repeat((-exponent - 1) as usize)),
        0..=6 => {
            let whole = exponent as usize + 1;
            let padded = format!("{digits:0<whole$}");
            format!("{sign}{}.{}", &padded[..whole], or_zero(&padded[whole..]))
        }
        _ => format!("{sign}{}.{}E{exponent}", &digits[..1], or_zero(&digits[1..])),
    }
}

/// As few digits as identify the number, but the better of two where one would do.
fn shortest_digits(value: f64, is_float: bool) -> (String, i32) {
    let text = if is_float { format!("{:e}", value as f32) } else { format!("{value:e}") };
    let text = if text.contains('.') { text } else { format!("{value:.1e}") };
    let (digits, exponent) = text.split_once('e').expect("written with an exponent");
    let digits = digits.replace('.', "");
    (digits.trim_end_matches('0').to_owned(), exponent.parse().expect("a small number"))
}

/// Before Java 19 there could be more digits than necessary.
fn old_digits(exponent: i32, fraction: u64, precision: i32) -> (String, i32) {
    let is_subnormal = exponent == -1023 || precision == 24 && exponent == -127;
    let binary = if is_subnormal {
        let shift = fraction.leading_zeros() as i32 - 11;
        Binary {
            exponent: exponent + 1 - shift,
            fraction: fraction << shift,
            precision: precision - shift,
        }
    } else {
        Binary { exponent, fraction: fraction | 1 << 52, precision }
    };
    digits(&binary)
}

#[cfg(test)]
mod tests {
    use super::{exact_decimal, shortest_digits};

    #[test]
    fn prints_few_digits_in_newer_versions() {
        let of = |value, is_float| shortest_digits(value, is_float);
        assert_eq!(of(f64::from(1.23456794e9f32), true), ("1234568".to_owned(), 9));
        assert_eq!(of(2e-323, false), ("2".to_owned(), -323));
        assert_eq!(of(f64::from_bits(1), false), ("49".to_owned(), -324));
        assert_eq!(of(100.0, false), ("1".to_owned(), 2));
    }

    #[test]
    fn prints_all_digits() {
        assert_eq!(exact_decimal(-0.0), "0");
        assert_eq!(exact_decimal(-10.5), "-10.5");
        assert_eq!(exact_decimal(1e22), "10000000000000000000000");
        assert_eq!(exact_decimal(2f64.powi(-20)), "9.5367431640625E-7");
        let tenth = "0.1000000000000000055511151231257827021181583404541015625";
        assert_eq!(exact_decimal(0.1), tenth);
    }
}
