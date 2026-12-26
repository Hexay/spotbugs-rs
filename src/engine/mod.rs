//! Port of the analysis driver in `FindBugs2`.

mod failures;
mod passes;
mod unparsed;

use std::mem::ManuallyDrop;
use std::path::Path;
use std::time::Instant;

use crate::analysis::Program;
use crate::bugs::BugReporter;
use crate::classpath::Input;
use crate::cli::{Settings, Stop};
use crate::detect::Shared;
use crate::plan::Plan;
use crate::project::SourceFinder;
use crate::report::{Dispatcher, LoadLog, Progress, RunInfo, Sink};
use crate::training;
use failures::{
    check_empty, check_paths, failure, io_exception, load_error, no_passes, read_source_info,
};
use passes::Analysis;

/// `ExitCodes`
const ERROR_FLAG: i32 = 4;
const MISSING_CLASS_FLAG: i32 = 2;
const BUGS_FOUND_FLAG: i32 = 1;

/// Analyzes the program, writes the reports and returns the exit code.
pub fn run(mut options: Settings) -> Result<i32, Stop> {
    let started = Instant::now();
    let java_home = options.java_home.take();
    let java_home = java_home.ok_or_else(|| failure("no JDK found; set JAVA_HOME"))?;
    let mut errors = std::mem::take(&mut options.errors);
    let source_info = read_source_info(&options, &errors)?;
    let mut progress = Progress::new(options.shows_progress);
    let scan_nested = options.scans_nested;
    check_paths(&options, &errors)?;
    let project = options.project();
    progress.start_archives(project.files.len() + project.aux_entries.len());
    let input = Input {
        files: &project.files,
        aux_entries: &project.aux_entries,
        java_home: &java_home,
        scan_nested,
    };
    let mut log = LoadLog { errors: &mut errors, progress: &mut progress };
    let program = match Program::load(&input, &mut log) {
        // Freeing the class path just before the process ends takes surprisingly long.
        Ok(program) => ManuallyDrop::new(program),
        Err(e) => return Err(load_error(&options, &errors, e)),
    };
    program.path.times.iter().for_each(|time| project.add_timestamp(*time));
    let mut shared = ManuallyDrop::new(Shared::new(&program, options.effort));
    shared.is_relaxed = options.is_relaxed;
    shared.source_info = source_info;
    training::configure(&options, &mut shared)
        .map_err(|e| io_exception(&options, &errors, e, 262))?;
    if program.path.app_classes().is_empty() {
        check_empty(&options, &program, &errors)?;
    }
    let release_name = name_first_report(&mut options);

    let mut sources = Vec::new();
    for project in &options.projects {
        let (finder, messages) = SourceFinder::new(&project.source_dirs);
        messages.into_iter().for_each(|message| errors.log(message));
        sources.push(finder);
    }
    let has_passes = !options.detectors.is_empty();
    let (java_version, vm_version) = java_versions(&java_home)?;
    let info = RunInfo {
        projects: &options.projects,
        sources: &sources,
        release_name,
        timestamp: options.projects.last().and_then(|project| project.timestamp),
        referenced_classes: if has_passes { program.found().count() } else { 0 },
        java_version,
        vm_version,
        started,
        has_profile: true,
    };
    let mut requests = std::mem::take(&mut options.reports);
    let shared_sink = match options.output.take() {
        Some((_, sink)) => {
            // It also replaces the reports' own files, which stay empty.
            requests.iter_mut().for_each(|request| request.sink = None);
            sink
        }
        None => Sink::Stdout,
    };
    let mut dispatcher = Dispatcher::new(requests, shared_sink, options.long_bug_codes);
    // The original still writes the reports then.
    let mut escaped = None;
    if has_passes {
        let problems = shared.classes.problems.clone();
        let mut reporter = BugReporter::new(dispatcher.collection(), problems.clone());
        reporter.lower_experimental = options.lowers_experimental;
        reporter.keeps_similar_apart = !options.merges_similar;
        let mut analysis = Analysis {
            program: &program,
            plan: Plan::new(&options.detectors),
            selection: &options.selection,
            sources: sources.last().expect("there always is a project"),
            dispatcher: &mut dispatcher,
            progress: &mut progress,
            reporter,
        };
        escaped = match analysis.run(&mut shared) {
            Err(Stop::Uncaught(exception)) => Some(exception),
            outcome => outcome.map(|()| None)?,
        };
        errors.missing_classes = problems.missing_classes();
        for (message, exception) in problems.take_errors() {
            match exception {
                Some(exception) => errors.log_exception(message, exception),
                None => errors.log(message),
            }
        }
    }
    let stats = std::mem::take(&mut shared.stats);
    let outcome = dispatcher.finish(&info, stats, &errors, options.quiet).map_err(failure)?;
    if let Some(exception) = outcome.escaped.or(escaped) {
        return Err(Stop::during_analysis(exception, options.exit_code));
    }
    if !has_passes {
        return Err(no_passes());
    }

    let flags = [
        (errors.affects_exit_code(), ERROR_FLAG),
        (!errors.missing_classes.is_empty(), MISSING_CLASS_FLAG),
        (outcome.has_bugs, BUGS_FOUND_FLAG),
    ];
    let code = flags.iter().filter(|(is_set, _)| *is_set).map(|(_, flag)| flag).sum();
    Ok(if options.exit_code { code } else { 0 })
}

/// `configureBugCollection`: returns the release name.
fn name_first_report(options: &mut Settings) -> String {
    if !options.reports.first().is_some_and(|request| request.format.has_collection()) {
        return String::new();
    }
    let name = options.project_name.clone();
    options.project().name.get_or_insert(name);
    options.release_name.clone()
}

/// `java.version` and `java.vm.version` of a JDK.
pub fn java_versions(java_home: &Path) -> Result<(String, String), Stop> {
    let release = std::fs::read_to_string(java_home.join("release")).map_err(failure)?;
    let property = |key| release_property(&release, key, java_home);
    Ok((property("JAVA_VERSION")?, property("JAVA_RUNTIME_VERSION")?))
}

fn release_property(release: &str, key: &str, java_home: &Path) -> Result<String, Stop> {
    let value = release.lines().find_map(|l| l.strip_prefix(key)?.strip_prefix('='));
    value.map(|v| v.trim().trim_matches('"').to_owned()).ok_or_else(|| {
        failure(format!("{key} not found in {}", java_home.join("release").display()))
    })
}
