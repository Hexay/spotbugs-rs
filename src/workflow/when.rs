//! Port of `Filter.getVersionNum`: versions that are given by number, release name or time.

use std::collections::BTreeMap;

use chrono::Utc;

use super::collection::{AppVersion, Collection};
use crate::cli::Stop;
use crate::java::{parse_date, JavaException};

const FRAME: &str = "edu.umd.cs.findbugs.workflow.Filter$FilterCommandLine.getVersionNum(Filter.java:";

/// The versions of a report, with the current one.
pub struct Versions {
    /// A later version hides an earlier one of the same name or time.
    known: Vec<AppVersion>,
    by_time: BTreeMap<i64, i64>,
    current: i64,
}

impl Versions {
    /// The past of one collection and the present of another.
    pub fn new(past: &Collection, present: &Collection) -> Self {
        let mut known = past.versions.clone();
        known.push(present.current_version());
        let by_time = known.iter().map(|version| (version.known_timestamp(), version.sequence));
        Self { by_time: by_time.collect(), current: present.sequence, known }
    }

    /// `getVersionNum`. `is_later` decides about a time between two versions.
    pub fn number(&self, when: &str, is_later: bool) -> Result<i64, Stop> {
        if matches!(when, "last" | "lastVersion") {
            return Ok(self.current);
        }
        if let Some(version) = self.known.iter().rev().find(|version| version.release == when) {
            return Ok(version.sequence);
        }
        if let Some(time) = time_of(when) {
            return Ok(self.near(time, is_later));
        }
        let number: i64 = when.parse().map_err(|_| {
            let message = format!("Could not interpret version specification of '{when}'");
            let frames = [&*format!("{FRAME}319)")];
            Stop::Uncaught(JavaException::new("java.lang.IllegalArgumentException", &message, &frames))
        })?;
        Ok(if number < 0 { self.current + 1 + number } else { number })
    }

    /// `getVersionNum` for a collection. -1 without a version.
    pub fn number_or_none(&self, when: Option<&str>, is_later: bool) -> Result<i64, Stop> {
        let number = when.map_or(Ok(-1), |when| self.number(when, is_later));
        number.map_err(|stop| stop.called_by(&[&format!("{FRAME}283)")]))
    }

    /// `getAppropriateSeq`
    fn near(&self, time: i64, is_later: bool) -> i64 {
        let found = if is_later {
            self.by_time.range(time..).next()
        } else {
            self.by_time.range(..time).next_back()
        };
        found.map_or(if is_later { i64::MAX } else { i64::MIN }, |(_, sequence)| *sequence)
    }
}

fn time_of(when: &str) -> Option<i64> {
    const DAY: i64 = 24 * 60 * 60 * 1000;
    match when.strip_suffix("daysAgo") {
        Some(days) => {
            let days: i32 = days.parse().ok()?;
            Some(Utc::now().timestamp_millis() - DAY * i64::from(days))
        }
        None => parse_date(when),
    }
}
