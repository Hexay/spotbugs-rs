//! `java.util.Date.toString`

use chrono::{DateTime, Datelike, Offset, TimeZone};

use super::local_zone;

/// The abbreviations that the JDK has for standard and for summer time.
const ZONES: [(&str, &str, &str); 34] = [
    ("Africa/Cairo", "EET", "EEST"),
    ("Africa/Johannesburg", "SAST", ""),
    ("America/Anchorage", "AKST", "AKDT"),
    ("America/Chicago", "CST", "CDT"),
    ("America/Denver", "MST", "MDT"),
    ("America/Halifax", "AST", "ADT"),
    ("America/Los_Angeles", "PST", "PDT"),
    ("America/New_York", "EST", "EDT"),
    ("America/Phoenix", "MST", ""),
    ("America/Toronto", "EST", "EDT"),
    ("Asia/Hong_Kong", "HKT", ""),
    ("Asia/Jerusalem", "IST", "IDT"),
    ("Asia/Calcutta", "IST", ""),
    ("Asia/Kolkata", "IST", ""),
    ("Asia/Seoul", "KST", ""),
    ("Asia/Shanghai", "CST", ""),
    ("Asia/Singapore", "SGT", ""),
    ("Asia/Tokyo", "JST", ""),
    ("Australia/Brisbane", "AEST", ""),
    ("Australia/Sydney", "AEST", "AEDT"),
    ("Etc/UTC", "UTC", ""),
    ("Europe/Athens", "EET", "EEST"),
    ("Europe/Berlin", "CET", "CEST"),
    ("Europe/Budapest", "CET", "CEST"),
    ("Europe/Helsinki", "EET", "EEST"),
    ("Europe/Kiev", "EET", "EEST"),
    ("Europe/Lisbon", "WET", "WEST"),
    ("Europe/London", "GMT", "BST"),
    ("Europe/Madrid", "CET", "CEST"),
    ("Europe/Moscow", "MSK", ""),
    ("Europe/Paris", "CET", "CEST"),
    ("Europe/Rome", "CET", "CEST"),
    ("Europe/Warsaw", "CET", "CEST"),
    ("Pacific/Auckland", "NZST", "NZDT"),
];

/// `None` if the abbreviation of the time zone is not known.
pub fn date_to_string(millis: i64) -> Option<String> {
    let local = local_zone();
    let date = DateTime::from_timestamp_millis(millis)?.with_timezone(&local);
    let (_, standard, summer) = ZONES.iter().find(|(name, ..)| *name == local.name())?;
    let offset = |month| {
        let start = local.with_ymd_and_hms(date.year(), month, 1, 0, 0, 0).earliest();
        start.map(|start| start.offset().fix().local_minus_utc())
    };
    let is_summer = date.offset().fix().local_minus_utc() > offset(1)?.min(offset(7)?);
    let zone = if is_summer { summer } else { standard };
    (!zone.is_empty()).then(|| date.format(&format!("%a %b %d %H:%M:%S {zone} %Y")).to_string())
}
