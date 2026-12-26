//! Port of `SortedBugCollection.writeXML`.

use std::time::Instant;

use chrono::{DateTime, Utc};
use cpu_time::ProcessTime;

use super::file_stats::write_file_stats;
use super::xml_bugs::{write_bugs, write_descriptions};
use super::{ErrorLog, ProjectStats, RelativeSources, XmlOutput};
use crate::bugs::{BugCollection, Plugin};
use crate::java::local_zone;
use crate::project::{Project, SourceFinder};

pub const SPOTBUGS_VERSION: &str = "4.10.5";
pub const SUMMARY_DATE: &str = "%a, %-d %b %Y %H:%M:%S %z";
const MIB: f64 = 1024.0 * 1024.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum XmlMode {
    Plain,
    WithMessages,
    /// Only the bugs, without errors and statistics.
    Minimal,
}

impl XmlMode {
    pub fn has_messages(self) -> bool {
        self == Self::WithMessages
    }
}

pub struct RunInfo<'a> {
    /// Reports refer to them by index.
    pub projects: &'a [Project],
    /// Of the project with the same index.
    pub sources: &'a [SourceFinder],
    pub release_name: String,
    /// Epoch milliseconds of the newest application class.
    pub timestamp: Option<i64>,
    pub referenced_classes: usize,
    pub java_version: String,
    pub vm_version: String,
    pub started: Instant,
    pub has_profile: bool,
}

impl RunInfo<'_> {
    /// The original only tells the first reporter about the analysis.
    pub fn as_seen_by_others(&self) -> Self {
        Self {
            release_name: String::new(),
            timestamp: None,
            referenced_classes: 0,
            java_version: self.java_version.clone(),
            vm_version: self.vm_version.clone(),
            has_profile: false,
            ..*self
        }
    }
}

pub struct Report<'a> {
    pub run: &'a RunInfo<'a>,
    pub bugs: &'a BugCollection,
    pub stats: &'a ProjectStats,
    pub errors: &'a ErrorLog,
    pub project: usize,
    pub mode: XmlMode,
}

impl Report<'_> {
    pub fn to_xml(&self) -> String {
        self.write(false)
    }

    /// `toDocument`
    pub fn to_document(&self) -> String {
        self.write(true)
    }

    fn write(&self, is_parsed_again: bool) -> String {
        let project = &self.run.projects[self.project];
        let has_messages = self.mode.has_messages();
        let sources = &self.run.sources[self.project];
        let relative = RelativeSources::new(&project.source_dirs, sources);
        let now = Utc::now().timestamp_millis();
        let timestamp = self.run.timestamp.unwrap_or(now);
        let mut xml = XmlOutput::begin_document();
        xml.is_parsed_again = is_parsed_again;
        xml.relative_sources = relative.as_ref().filter(|_| has_messages);
        xml.start_tag("BugCollection");
        xml.attribute("version", SPOTBUGS_VERSION);
        xml.attribute("sequence", 0);
        xml.attribute("timestamp", timestamp);
        xml.attribute("analysisTimestamp", now);
        xml.attribute("release", &self.run.release_name);
        xml.stop_tag();

        write_project(&mut xml, project);
        write_bugs(&mut xml, self.bugs, self.mode.has_messages(), |_| false);
        if has_messages {
            write_descriptions(&mut xml, self.bugs);
        }
        if self.mode != XmlMode::Minimal {
            self.errors.collected().write_xml(&mut xml);
            self.write_summary(&mut xml, timestamp);
        }
        for empty in ["ClassFeatures", "History"] {
            xml.open_tag(empty);
            xml.close_tag(empty);
        }
        xml.close_tag("BugCollection");
        xml.finish()
    }

    fn write_summary(&self, xml: &mut XmlOutput, timestamp: i64) {
        xml.start_tag("FindBugsSummary");
        xml.attribute("timestamp", summary_date(timestamp));
        xml.attribute("total_classes", self.stats.total_classes());
        xml.attribute("referenced_classes", self.run.referenced_classes);
        xml.attribute("total_bugs", self.stats.bugs.total());
        xml.attribute("total_size", self.stats.total_size());
        xml.attribute("num_packages", self.stats.packages.len());
        xml.attribute("java_version", &self.run.java_version);
        xml.attribute("vm_version", &self.run.vm_version);
        write_measurements(xml, self.run.started);
        self.stats.bugs.write_priorities(xml);
        xml.stop_tag();
        if self.mode.has_messages() {
            write_file_stats(xml, self.stats.sizes(), self.bugs);
        }
        self.stats.write_packages(xml);
        write_profile(xml, self.run.has_profile);
        xml.close_tag("FindBugsSummary");
    }
}

/// `TIMESTAMP_FORMAT` of `ProjectStats`, for epoch milliseconds.
pub fn summary_date(timestamp: i64) -> String {
    let date = DateTime::from_timestamp_millis(timestamp).unwrap_or_default();
    date.with_timezone(&local_zone()).format(SUMMARY_DATE).to_string()
}

/// Per-engine ClassProfile timings describe the Java implementation and have no counterpart.
/// Only the line breaks around them stay.
pub fn write_profile(xml: &mut XmlOutput, has_entries: bool) {
    xml.open_tag("FindBugsProfile");
    if has_entries {
        xml.end_line();
    }
    xml.close_tag("FindBugsProfile");
}

/// `Project.writeXML`
pub fn write_project(xml: &mut XmlOutput, project: &Project) {
    xml.start_tag("Project");
    if let Some(name) = &project.name {
        xml.attribute("projectName", name);
    }
    xml.stop_tag();
    let lists = [
        ("Jar", &project.files),
        ("AuxClasspathEntry", &project.aux_entries),
        ("SrcDir", &project.source_dirs),
        ("WrkDir", &project.working_dirs),
    ];
    for (tag, paths) in lists {
        paths.iter().for_each(|path| xml.text_element(tag, path));
    }
    if let Some(filter) = project.suppressions.as_ref().filter(|filter| !filter.is_empty()) {
        xml.open_tag("SuppressionFilter");
        filter.write_xml(xml);
        xml.close_tag("SuppressionFilter");
    }
    if let Some(is_enabled) = project.enables_core_plugin {
        xml.start_tag("Plugin");
        xml.attribute("id", Plugin::core().id);
        xml.attribute("enabled", is_enabled);
        xml.stop_empty_tag();
    }
    xml.close_tag("Project");
}

/// Machine measurements that differ on every run. There is no Java heap or collector here, so
/// `peak_mbytes` is current physical memory, and the heap limit and GC time are zero.
pub fn write_measurements(xml: &mut XmlOutput, started: Instant) {
    let memory = memory_stats::memory_stats().map_or(0.0, |m| m.physical_mem as f64 / MIB);
    let values = [
        ("cpu_seconds", ProcessTime::now().as_duration().as_secs_f64()),
        ("clock_seconds", started.elapsed().as_secs_f64()),
        ("peak_mbytes", memory),
        ("alloc_mbytes", 0.0),
        ("gc_seconds", 0.0),
    ];
    for (name, value) in values {
        xml.attribute(name, format!("{value:.2}"));
    }
}
