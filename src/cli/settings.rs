//! What a command line asks for: the fields of `TextUICommandLine`.

use std::collections::HashSet;
use std::path::PathBuf;

use super::Preferences;
use crate::bugs::{NORMAL_PRIORITY, VISIBLE_RANK_MAX};
use crate::dataflow::Effort;
use crate::detect::Detector;
use crate::filter::ClassScreener;
use crate::project::Project;
use crate::report::{Decorators, ErrorLog, PriorityAdjuster, ReportRequest, Selection, Sink};

pub struct Settings {
    /// The JDK whose classes the program uses.
    pub java_home: Option<PathBuf>,
    /// Every option with its argument, in the order of `parsedOptions`.
    pub(super) parsed: Vec<(&'static str, String)>,
    pub reports: Vec<ReportRequest>,
    /// Absolute paths of the files of `reports`: only the first report for a file counts.
    pub(super) report_files: Vec<PathBuf>,
    /// `-output`, which replaces the target of every report.
    pub output: Option<(PathBuf, Sink)>,
    /// The last one is analyzed. Reports keep the one that was the last when they were asked for.
    pub projects: Vec<Project>,
    pub(super) preferences: Preferences,
    pub(super) screener: ClassScreener,
    pub(super) adjuster: PriorityAdjuster,
    pub(super) decorators: Decorators,
    pub(super) categories: Option<HashSet<String>>,
    pub(super) max_priority: i32,
    pub(super) max_rank: i32,
    /// `-redoAnalysis`: the report with the project.
    pub(super) redo_file: Option<String>,
    /// `-sourceInfo`
    pub source_info_file: Option<String>,
    /// `-train`: where to write databases instead of looking for bugs.
    pub training_output: Option<String>,
    /// `-useTraining`
    pub training_input: Option<String>,
    pub(super) reads_files_from_input: bool,
    pub(super) used_input: bool,
    pub(super) applies_suppressions: bool,
    pub(super) prints_configuration: bool,
    pub(super) prints_version: bool,
    /// Complete after `configure`.
    pub detectors: Vec<&'static Detector>,
    /// Complete after `configure`.
    pub selection: Selection,
    pub effort: Effort,
    pub merges_similar: bool,
    pub lowers_experimental: bool,
    pub is_relaxed: bool,
    pub scans_nested: bool,
    pub allows_no_classes: bool,
    pub shows_progress: bool,
    pub long_bug_codes: bool,
    pub quiet: bool,
    pub exit_code: bool,
    pub project_name: String,
    pub release_name: String,
    /// What went wrong before the analysis.
    pub errors: ErrorLog,
}

impl Settings {
    pub fn project(&mut self) -> &mut Project {
        self.projects.last_mut().expect("there always is a project")
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            java_home: None,
            parsed: Vec::new(),
            reports: Vec::new(),
            report_files: Vec::new(),
            output: None,
            projects: vec![Project::default()],
            preferences: Preferences::default(),
            screener: ClassScreener::default(),
            adjuster: PriorityAdjuster::default(),
            decorators: Decorators::default(),
            categories: None,
            max_priority: NORMAL_PRIORITY,
            max_rank: VISIBLE_RANK_MAX,
            redo_file: None,
            source_info_file: None,
            training_output: None,
            training_input: None,
            reads_files_from_input: false,
            used_input: false,
            applies_suppressions: false,
            prints_configuration: false,
            prints_version: false,
            detectors: Vec::new(),
            selection: Selection::default(),
            effort: Effort::Default,
            merges_similar: true,
            lowers_experimental: false,
            is_relaxed: false,
            scans_nested: true,
            allows_no_classes: false,
            shows_progress: false,
            long_bug_codes: false,
            quiet: false,
            exit_code: false,
            project_name: String::new(),
            release_name: String::new(),
            errors: ErrorLog::default(),
        }
    }
}
