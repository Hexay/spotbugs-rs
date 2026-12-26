//! Ports of `configureEngine` and `FindBugs2.setUserPreferences`: what happens between the options
//! and the analysis.

use super::stop::{log_as, Result, CONFIGURE_CALLERS};
use super::{Preferences, Settings, Stop};
use crate::bugs::{Catalog, DetectorInfo, Plugin};
use crate::detect::Detector;
use crate::filter::{read_baseline, unreadable_report, Filter};
use crate::java::JavaException;
use crate::project::{Project, ProjectError};
use crate::report::{Format, ReportRequest, Selection, MAIN_CALLERS};

const CONFIGURE: &str = "edu.umd.cs.findbugs.TextUICommandLine.configureEngine(TextUICommandLine.java:";

/// Their values come from the preferences instead.
const OVERRIDDEN: [&str; 5] = ["-maxRank", "-low", "-medium", "-high", "-dontCombineWarnings"];

impl Settings {
    pub(super) fn configure(&mut self) -> Result<()> {
        if let Some(file) = self.redo_file.take() {
            self.redo(&file)?;
        }
        if self.reports.is_empty() {
            if self.names_xml_output() {
                let thrown = [&*format!("{CONFIGURE}662)")];
                let message = "No bug reporter configured";
                let exception =
                    JavaException::new("java.lang.IllegalStateException", message, &thrown);
                return Err(Stop::Uncaught(exception.called_by(&CONFIGURE_CALLERS)));
            }
            let project = self.projects.len() - 1;
            self.reports.push(ReportRequest { format: Format::Text, sink: None, project });
        }
        let engine_rank = self.max_rank;
        if let Some((_, file)) = self.parsed.iter().find(|(name, _)| *name == "-userPrefs") {
            self.max_priority = self.preferences.min_priority;
            self.max_rank = self.preferences.min_rank;
            self.effort = self.preferences.effort();
            self.merges_similar = self.preferences.merges_similar;
            self.preferences.resolve_files(file);
            if self.parsed.iter().any(|(name, _)| OVERRIDDEN.contains(name)) {
                let options = OVERRIDDEN.join(", ");
                let message = format!(
                    "Following given command line options are overridden by the user preferences \
                     file: '[{options}]'. Options from file {file} will be used."
                );
                log_as("WARNING", "TextUICommandLine", "configureEngine", &message);
            }
        }
        self.selection = Selection {
            categories: self.categories.take(),
            screener: std::mem::take(&mut self.screener),
            decorators: std::mem::take(&mut self.decorators),
            adjuster: std::mem::take(&mut self.adjuster),
            max_priority: self.max_priority,
            max_rank: self.max_rank,
            is_relaxed: self.is_relaxed,
            ..Selection::default()
        };
        self.read_filters();
        if self.applies_suppressions {
            let suppressions = self.project().suppressions.clone();
            self.selection.excluded.extend(suppressions);
        }
        self.detectors = self.choose_detectors(engine_rank);
        Ok(())
    }

    /// The project of a report, without its preferences.
    fn redo(&mut self, file: &str) -> Result<()> {
        let project = Project::read(file).map_err(|e| {
            // TODO: the exceptions of the original for wrong content.
            let reason = match e {
                ProjectError::Unreadable(e) => {
                    let exception = unreadable_report(file, &e);
                    let exception = exception.called_by(&[&format!("{CONFIGURE}637)")]);
                    return Stop::Uncaught(exception.called_by(&CONFIGURE_CALLERS));
                }
                ProjectError::WrongName => "only names in .xml are ported".to_owned(),
                ProjectError::WithoutTag => "it is not XML".to_owned(),
                ProjectError::WrongContent(message) | ProjectError::Invalid(message) => message,
            };
            Stop::Unsupported(format!("cannot read the analysis results in {file}: {reason}"))
        })?;
        self.projects.push(project);
        self.preferences = Preferences::default();
        Ok(())
    }

    fn read_filters(&mut self) {
        let used = |files: &super::preferences::FilterFiles| -> Vec<String> {
            files.iter().filter(|(_, is_used)| **is_used).map(|(name, _)| name.clone()).collect()
        };
        const BASELINE: [&str; 2] = [
            "edu.umd.cs.findbugs.FindBugs.configureBaselineFilter(FindBugs.java:484)",
            "edu.umd.cs.findbugs.FindBugs2.excludeBaselineBugs(FindBugs2.java:409)",
        ];
        const FILTER: [&str; 2] = [
            "edu.umd.cs.findbugs.FindBugs.configureFilter(FindBugs.java:467)",
            "edu.umd.cs.findbugs.FindBugs2.addFilter(FindBugs2.java:404)",
        ];
        let mut errors = Vec::new();
        for file in used(&self.preferences.baseline_files) {
            match read_baseline(&file) {
                Ok(hashes) => self.selection.known_hashes.extend(hashes),
                Err(e) => errors.push((file, e.called_by(&BASELINE), 516)),
            }
        }
        for (files, target, line) in [
            (&self.preferences.include_files, &mut self.selection.included, 532),
            (&self.preferences.exclude_files, &mut self.selection.excluded, 551),
        ] {
            for file in used(files) {
                match Filter::read(&file) {
                    Ok(filter) => target.push(filter),
                    Err(e) => errors.push((file, e.called_by(&FILTER), line)),
                }
            }
        }
        for (file, e, line) in errors {
            let message = format!("Unable to read filter: {file} : {}", e.message());
            let callers = [
                &format!("edu.umd.cs.findbugs.FindBugs2.configureFilters(FindBugs2.java:{line})"),
                "edu.umd.cs.findbugs.FindBugs2.setUserPreferences(FindBugs2.java:505)",
                &format!("{CONFIGURE}750)"),
            ];
            let e = e.called_by(&callers).called_by(&CONFIGURE_CALLERS).called_by(&MAIN_CALLERS);
            self.errors.log_exception(message, e);
        }
    }

    /// `FindBugs.isDetectorEnabled`, in the order of the plugin.
    fn choose_detectors(&self, max_rank: i32) -> Vec<&'static Detector> {
        let is_training = self.training_output.is_some();
        let choose = |info: &'static DetectorInfo| {
            let detector = Detector::by_name(info.name)?;
            let is_chosen = detector.runs_with(self.effort, is_training)
                && (detector.is_first_pass() || can_report(info, max_rank));
            is_chosen.then_some(detector)
        };
        let enabled = Plugin::core().detectors.iter().filter(|info| self.preferences.is_enabled(info));
        enabled.filter_map(choose).collect()
    }
}

/// Not if all the detector reports has a higher rank.
fn can_report(info: &DetectorInfo, max_rank: i32) -> bool {
    let ranks = info.reports.iter().map(|kind| Catalog::get().pattern(kind).base_rank);
    ranks.min().map_or(true, |rank| rank <= max_rank)
}
