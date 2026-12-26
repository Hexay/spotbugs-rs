//! `ZoneId.systemDefault` with the history of its offsets, which Windows does not have.

use std::sync::OnceLock;

use chrono::{Duration, LocalResult, NaiveDateTime, TimeZone};
use chrono_tz::Tz;

/// UTC if the operating system has no known time zone, like the JDK.
pub fn local_zone() -> Tz {
    static ZONE: OnceLock<Tz> = OnceLock::new();
    *ZONE.get_or_init(|| {
        let name = iana_time_zone::get_timezone().ok();
        name.and_then(|name| name.parse().ok()).unwrap_or(Tz::UTC)
    })
}

/// Epoch milliseconds by `ZoneRules.getOffset(LocalDateTime)`: the offset before a change wins,
/// for times that occur twice and for those that are left out.
pub fn local_millis(time: NaiveDateTime) -> Option<i64> {
    let zone = local_zone();
    match zone.from_local_datetime(&time) {
        LocalResult::Single(found) | LocalResult::Ambiguous(found, _) => {
            Some(found.timestamp_millis())
        }
        LocalResult::None => {
            let day = Duration::days(1);
            let before = zone.from_local_datetime(&(time - day)).earliest()?;
            Some((before + day).timestamp_millis())
        }
    }
}
