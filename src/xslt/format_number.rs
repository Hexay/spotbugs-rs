//! `format-number()` for pictures without grouping, signs and exponents.

use super::xpath::Result;

/// Digits before and after the point: how many must be there, and how many may.
struct Picture<'a> {
    prefix: &'a str,
    suffix: &'a str,
    least_whole: usize,
    least_decimals: usize,
    most_decimals: usize,
}

pub fn format_number(value: f64, picture: &str) -> Result<String> {
    let picture = Picture::parse(picture)?;
    if value.is_nan() {
        return Ok("NaN".to_owned());
    }
    let sign = if value < 0.0 { "-" } else { "" };
    let factor = if picture.suffix.contains('%') || picture.prefix.contains('%') { 2 } else { 0 };
    let digits = if value.is_infinite() {
        "Infinity".to_owned()
    } else {
        picture.format(&value.abs().to_string(), factor)
    };
    Ok(format!("{sign}{}{digits}{}", picture.prefix, picture.suffix))
}

impl<'a> Picture<'a> {
    fn parse(picture: &'a str) -> Result<Self> {
        let is_active = |c: char| matches!(c, '#' | '0' | '.');
        let is_unknown = |c: char| c.is_ascii_digit() && c != '0' || matches!(c, ',' | ';' | '‰');
        let start = picture.find(is_active);
        let start = start.filter(|_| !picture.contains(is_unknown));
        let start = start.ok_or_else(|| format!("the number format {picture} is not ported"))?;
        let end = picture.rfind(is_active).map_or(picture.len(), |index| index + 1);
        let (whole, decimals) = picture[start..end].split_once('.').unwrap_or((&picture[start..end], ""));
        let zeros = |digits: &str| digits.matches('0').count();
        Ok(Self {
            prefix: &picture[..start],
            suffix: &picture[end..],
            least_whole: zeros(whole),
            least_decimals: zeros(decimals),
            most_decimals: decimals.len(),
        })
    }

    /// Rounds half to even, on the decimal digits. `shift` moves the point to the right.
    fn format(&self, value: &str, shift: usize) -> String {
        let (whole, decimals) = value.split_once('.').unwrap_or((value, ""));
        let mut digits: Vec<u8> = whole.bytes().chain(decimals.bytes()).map(|b| b - b'0').collect();
        let mut point = whole.len() + shift;
        if digits.len() < point + self.most_decimals {
            digits.resize(point + self.most_decimals, 0);
        }
        let rest = digits.split_off(point + self.most_decimals);
        let is_tie = rest.first() == Some(&5) && rest[1..].iter().all(|&digit| digit == 0);
        let is_odd = digits.last().is_some_and(|digit| digit % 2 == 1);
        if rest.first().is_some_and(|&digit| digit >= 5) && (!is_tie || is_odd) {
            let kept = digits.iter().rposition(|&digit| digit != 9);
            let first_nine = kept.map_or(0, |index| index + 1);
            digits[first_nine..].fill(0);
            match kept {
                Some(index) => digits[index] += 1,
                None => {
                    digits.insert(0, 1);
                    point += 1;
                }
            }
        }
        let text: String = digits.iter().map(|digit| char::from(b'0' + digit)).collect();
        let (whole, decimals) = text.split_at(point);
        let whole = whole.trim_start_matches('0');
        let mut decimals = decimals.to_owned();
        while decimals.len() > self.least_decimals && decimals.ends_with('0') {
            decimals.pop();
        }
        let point = if decimals.is_empty() { "" } else { "." };
        format!("{whole:0>width$}{point}{decimals}", width = self.least_whole)
    }
}

#[cfg(test)]
mod tests {
    use super::format_number;

    #[test]
    fn formats_like_the_original() {
        let format = |value, picture| format_number(value, picture).unwrap();
        assert_eq!(format(0.0, "#######0.00"), "0.00");
        assert_eq!(format(3.14159, "#######0.00"), "3.14");
        assert_eq!(format(0.125, "#0.00"), "0.12");
        assert_eq!(format(99.996, "#0.00"), "100.00");
        assert_eq!(format(0.4567, "##0.0%"), "45.7%");
        assert_eq!(format(f64::INFINITY, "#0.00"), "Infinity");
    }
}
