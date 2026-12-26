//! Port of the state of `SortedBugCollection`, apart from reading and writing.

use std::collections::BTreeMap;

use chrono::Utc;

use super::stats::ProjectStats;
use super::Run;
use crate::bugs::{BugCollection, BugInstance};
use crate::cli::Stop;
use crate::java::{date_to_string, null_pointer_exception, JavaHashMap};
use crate::project::Project;
use crate::report::{ErrorLog, SPOTBUGS_VERSION};

#[derive(Debug, Clone, PartialEq)]
pub struct AppVersion {
    pub sequence: i64,
    /// Epoch milliseconds.
    pub timestamp: i64,
    pub release: String,
    pub class_count: i64,
    pub code_size: i64,
}

impl AppVersion {
    pub fn new(sequence: i64) -> Self {
        let timestamp = Utc::now().timestamp_millis();
        Self { sequence, timestamp, release: String::new(), class_count: 0, code_size: 0 }
    }

    /// `getTimestamp`: now if there is none.
    pub fn known_timestamp(&self) -> i64 {
        if self.timestamp <= 0 { Utc::now().timestamp_millis() } else { self.timestamp }
    }

    /// `new Date(getTimestamp()).toString()`
    pub fn date(&self) -> Result<String, Stop> {
        date_to_string(self.known_timestamp()).ok_or_else(|| {
            Stop::Unsupported("the local time zone of a version is not known".to_owned())
        })
    }
}

/// The names of the features of a class in the order of a Java `HashSet`.
pub type Features = JavaHashMap<String, ()>;

pub struct Collection {
    pub bugs: BugCollection,
    pub project: Project,
    pub stats: ProjectStats,
    pub errors: ErrorLog,
    /// By class name.
    pub features: BTreeMap<String, Features>,
    pub versions: Vec<AppVersion>,
    pub sequence: i64,
    /// Of SpotBugs. `None` if a report has none.
    pub analysis_version: Option<String>,
    pub timestamp: i64,
    pub analysis_timestamp: i64,
    pub release: String,
    pub has_messages: bool,
    pub applies_suppressions: bool,
}

impl Collection {
    pub fn new(run: &Run) -> Self {
        let now = Utc::now().timestamp_millis();
        Self {
            bugs: BugCollection::default(),
            project: Project::default(),
            stats: ProjectStats::new(now, run.java.vm_version.clone()),
            errors: ErrorLog::default(),
            features: BTreeMap::new(),
            versions: Vec::new(),
            sequence: 0,
            analysis_version: Some(SPOTBUGS_VERSION.to_owned()),
            timestamp: -1,
            analysis_timestamp: now,
            release: String::new(),
            has_messages: false,
            applies_suppressions: false,
        }
    }

    /// `createEmptyCollectionWithMetadata`. The bug counts of this collection are cleared too,
    /// because the original shares them.
    pub fn without_bugs(&self) -> Self {
        let stats = self.stats.clone();
        stats.clear_bug_counts();
        Self {
            bugs: BugCollection::default(),
            project: self.project.clone(),
            stats,
            errors: self.errors.clone(),
            features: self.features.clone(),
            versions: self.versions.clone(),
            sequence: self.sequence,
            analysis_version: self.analysis_version.clone(),
            timestamp: self.timestamp,
            analysis_timestamp: self.analysis_timestamp,
            release: self.release.clone(),
            has_messages: false,
            applies_suppressions: false,
        }
    }

    /// `add(bug, false)`
    pub fn add_unchanged(&mut self, bug: BugInstance) -> bool {
        let counted = (!bug.history.is_dead()).then(|| bug.clone());
        let is_new = self.bugs.add(bug);
        if let Some(bug) = counted.filter(|_| is_new) {
            self.stats.add_bug(&bug);
        }
        is_new
    }

    pub fn current_version(&self) -> AppVersion {
        AppVersion {
            sequence: self.sequence,
            timestamp: self.timestamp,
            release: self.release.clone(),
            class_count: self.stats.class_count(),
            code_size: self.stats.code_size(),
        }
    }

    /// `getAppVersionFromSequenceNumber`
    pub fn version(&self, sequence: i64) -> Option<AppVersion> {
        let known = self.versions.iter().find(|version| version.sequence == sequence);
        known.cloned().or_else(|| (sequence == self.sequence).then(|| self.current_version()))
    }

    pub fn clear_versions(&mut self) {
        self.versions.clear();
        self.sequence = 0;
    }

    /// Makes a version of the past the current one, but leaves the bugs as they are.
    pub fn return_to(&mut self, sequence: i64, caller: &str) -> Result<(), Stop> {
        if sequence < self.sequence {
            let version = self.version(sequence).ok_or_else(|| {
                const REASON: &str = "Cannot invoke \"edu.umd.cs.findbugs.AppVersion.getReleaseName()\" because the return value of \"edu.umd.cs.findbugs.SortedBugCollection.getAppVersionFromSequenceNumber(long)\" is null";
                Stop::Uncaught(null_pointer_exception(REASON, &[caller]))
            })?;
            self.timestamp = version.known_timestamp();
            self.release = version.release;
            self.trim_versions(sequence);
        }
        Ok(())
    }

    fn trim_versions(&mut self, kept: i64) {
        self.versions.truncate(kept.max(0) as usize);
        self.sequence = self.versions.len() as i64;
    }
}
