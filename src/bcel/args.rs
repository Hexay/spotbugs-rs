//! `org.apache.bcel.util.Args`

use super::failure::{class_format, Read};

/// The original says 0 whatever is required.
pub fn require(value: i32, required: i32, name: &str) -> Read<()> {
    if value == required {
        return Ok(());
    }
    called(class_format(&format!("{name} [Value must be 0: {}]", grouped(value.into()))), &["require", "42"])
}

pub fn require0(value: i32, name: &str) -> Read<()> {
    called(require(value, 0, name), &["require0", "55"])
}

/// An index that may be the size of the constant pool, too.
pub fn require_index(value: u16, max: usize, name: &str) -> Read<()> {
    if usize::from(value) <= max {
        return Ok(());
    }
    let [max, value] = [max as i64, value.into()].map(grouped);
    let message = format!("{name} [Value out of range (0 - {max}) for type u2: {value}]");
    called(class_format(&message), &["requireU2", "89"])
}

/// The original mentions the largest number instead of the limit.
pub fn require_u4(value: i32, max: i32, name: impl FnOnce() -> String) -> Read<()> {
    if (0..=max).contains(&value) {
        return Ok(());
    }
    let [largest, value] = [i32::MAX.into(), i64::from(value as u32)].map(grouped);
    let message = format!("{} [Value out of range (0 - {largest}) for type u4: {value}]", name());
    called(class_format(&message), &["requireU4", "135"])
}

/// `Attribute.<init>` requires it.
pub fn require_length(length: i32, class: &str) -> Read<()> {
    let checked = require_u4(length, i32::MAX, || format!("{class} attribute length"));
    called(called(checked, &["requireU4", "150"]), &["requireU4", "161"])
}

fn called(checked: Read<()>, [method, line]: &[&str; 2]) -> Read<()> {
    checked.map_err(|e| {
        let frame = format!("org.apache.bcel.util.Args.{method}(Args.java:{line})");
        Box::new(e.called_by(&[&frame]))
    })
}

/// `%,d`
pub fn grouped(value: i64) -> String {
    let digits = value.unsigned_abs().to_string();
    let mut out = String::from(if value < 0 { "-" } else { "" });
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index) % 3 == 0 {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::grouped;

    #[test]
    fn groups_digits() {
        assert_eq!([0, 999, 1000, -123456, 1234567].map(grouped), ["0", "999", "1,000", "-123,456", "1,234,567"]);
    }
}
