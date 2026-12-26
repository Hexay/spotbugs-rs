//! `java.util.Date`

use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime, TimeZone, Utc};

use super::local_zone;

const MONTHS_START: usize = 9;
const WORDS: [&str; 32] = [
    "am", "pm", "monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday",
    "january", "february", "march", "april", "may", "june", "july", "august", "september",
    "october", "november", "december", "gmt", "ut", "utc", "est", "edt", "cst", "cdt", "mst",
    "mdt", "pst", "pdt",
];
/// In hours west of Greenwich, from `gmt` on.
const ZONES_START: usize = 21;
const ZONES: [i32; 11] = [0, 0, 0, 5, 4, 6, 5, 7, 6, 8, 7];

#[derive(Default)]
struct Fields {
    year: Option<i32>,
    month: Option<i32>,
    day: Option<i32>,
    hour: Option<i32>,
    minute: Option<i32>,
    second: Option<i32>,
    /// Minutes west of Greenwich.
    offset: Option<i32>,
}

/// `Date.parse` in epoch milliseconds. `None` for its `IllegalArgumentException`.
pub fn parse_date(text: &str) -> Option<i64> {
    let text: Vec<char> = text.chars().collect();
    let mut fields = Fields::default();
    let mut before = '\0';
    let mut i = 0;
    while let Some(&c) = text.get(i) {
        i += 1;
        if c <= ' ' || c == ',' {
            continue;
        }
        if c == '(' {
            i = end_of_comment(&text, i);
        } else if c.is_ascii_digit() {
            let start = i - 1;
            i = end_of(&text, i, |c| c.is_ascii_digit());
            let digits = text[start..i].iter().filter_map(|c| c.to_digit(10));
            let number = digits.fold(0i32, |n, d| n.wrapping_mul(10).wrapping_add(d as i32));
            fields.number(number, before, text.get(i).copied())?;
            before = '\0';
        } else if matches!(c, '/' | ':' | '+' | '-') {
            before = c;
        } else {
            let start = i - 1;
            i = end_of(&text, i, |c| c.is_ascii_alphabetic());
            if i <= start + 1 {
                return None;
            }
            fields.word(&text[start..i].iter().collect::<String>())?;
            before = '\0';
        }
    }
    fields.time()
}

fn end_of(text: &[char], start: usize, belongs: impl Fn(char) -> bool) -> usize {
    start + text[start..].iter().take_while(|&&c| belongs(c)).count()
}

fn end_of_comment(text: &[char], start: usize) -> usize {
    let mut depth = 1;
    for (i, c) in text.iter().enumerate().skip(start) {
        depth += match c {
            '(' => 1,
            ')' => -1,
            _ => 0,
        };
        if depth == 0 {
            return i + 1;
        }
    }
    text.len()
}

impl Fields {
    /// `after` is `None` at the end of the text.
    fn number(&mut self, n: i32, before: char, after: Option<char>) -> Option<()> {
        let byte = n as i8 as i32;
        if before == '+' || before == '-' && self.year.is_some() {
            let minutes = if n < 24 { n * 60 } else { n % 100 + n / 100 * 60 };
            if !matches!(self.offset, None | Some(0)) {
                return None;
            }
            // An offset of -1 means that there is none.
            let offset = if before == '+' { -minutes } else { minutes };
            self.offset = Some(offset).filter(|offset| *offset != -1);
        } else if n >= 70 {
            let is_end = after.is_none_or(|c| c <= ' ' || c == ',' || c == '/');
            if self.year.is_some() || !is_end {
                return None;
            }
            self.year = Some(n);
        } else if after == Some(':') {
            set_first([&mut self.hour, &mut self.minute], byte)?;
        } else if after == Some('/') {
            if known(self.month).is_none() {
                self.month = Some((n - 1) as i8 as i32);
            } else {
                set_first([&mut self.day], byte)?;
            }
        } else if after.is_some_and(|c| c != ',' && c > ' ' && c != '-') {
            return None;
        } else if known(self.hour).is_some() && known(self.minute).is_none() {
            self.minute = Some(byte);
        } else if known(self.minute).is_some() && known(self.second).is_none() {
            self.second = Some(byte);
        } else if known(self.day).is_none() {
            self.day = Some(byte);
        } else if self.year.is_none() && known(self.month).is_some() {
            self.year = Some(n);
        } else {
            return None;
        }
        Some(())
    }

    /// The start of a word is enough, and the last one with it counts.
    fn word(&mut self, word: &str) -> Option<()> {
        let word = word.to_ascii_lowercase();
        let index = WORDS.iter().rposition(|known| known.starts_with(&word))?;
        match index {
            0 | 1 => {
                let hour = self.hour.filter(|hour| (1..=12).contains(hour))?;
                self.hour = Some(hour % 12 + if index == 1 { 12 } else { 0 });
            }
            MONTHS_START..ZONES_START => {
                if known(self.month).is_some() {
                    return None;
                }
                self.month = Some((index - MONTHS_START) as i32);
            }
            ZONES_START.. => self.offset = Some(ZONES[index - ZONES_START] * 60),
            _ => {}
        }
        Some(())
    }

    fn time(&self) -> Option<i64> {
        let mut year = self.year?;
        let (month, day) = (known(self.month)?, known(self.day)?);
        if year < 100 {
            let century_start = Utc::now().year() - 80;
            year += century_start / 100 * 100;
            if year < century_start {
                year += 100;
            }
        }
        let months = i64::from(year) * 12 + i64::from(month);
        let first = NaiveDate::from_ymd_opt((months / 12) as i32, (months % 12) as u32 + 1, 1)?;
        let part = |field| i64::from(known(field).unwrap_or(0));
        let time = first.and_hms_opt(0, 0, 0)?
            + Duration::days(i64::from(day) - 1)
            + Duration::hours(part(self.hour))
            + Duration::minutes(part(self.minute))
            + Duration::seconds(part(self.second));
        match self.offset {
            None => local_millis(time),
            Some(minutes) => Some(time.and_utc().timestamp_millis() + i64::from(minutes) * 60_000),
        }
    }
}

/// The original takes negative values for missing ones.
fn known(field: Option<i32>) -> Option<i32> {
    field.filter(|value| *value >= 0)
}

fn set_first<const N: usize>(fields: [&mut Option<i32>; N], value: i32) -> Option<()> {
    let field = fields.into_iter().find(|field| known(**field).is_none())?;
    *field = Some(value);
    Some(())
}

/// Unlike `ZoneRules`, takes the later of two possible times.
fn local_millis(time: NaiveDateTime) -> Option<i64> {
    let zone = local_zone();
    let found = zone.from_local_datetime(&time);
    if let Some(time) = found.latest() {
        return Some(time.timestamp_millis());
    }
    // In the gap when clocks go forward.
    let before = zone.from_local_datetime(&(time - Duration::hours(1))).latest()?;
    Some((before + Duration::hours(1)).timestamp_millis())
}

#[cfg(test)]
mod tests {
    use super::parse_date;

    #[test]
    fn parses_the_usual_forms() {
        let expected = Some(1_500_003_600_000);
        assert_eq!(parse_date("Fri, 14 Jul 2017 03:40:00 GMT"), expected);
        assert_eq!(parse_date("7/14/2017 3:40 am UTC"), expected);
        assert_eq!(parse_date("14 July 2017 04:40:00 +0100"), expected);
    }

    #[test]
    fn refuses_what_is_no_date() {
        for text in ["1", "-1", "r1", "2017", "last", "3daysAgo", "14 Jul 2017 x"] {
            assert_eq!(parse_date(text), None, "{text}");
        }
    }
}
