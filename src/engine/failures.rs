//! Ways for the analysis to end early, and what the original prints then.

use std::io;
use std::path::Path;

use crate::analysis::Program;
use crate::bugs::SourceInfo;
use crate::classpath::BrokenFile;
use crate::cli::{Settings, Stop};
use crate::java::{JavaException, FRAMES_OF_READ, LINE_END};
use crate::report::{single_file_exception, ErrorLog, EXECUTE_CALLERS};

const EXECUTE: &str = "edu.umd.cs.findbugs.FindBugs2.execute(FindBugs2.java:";

pub fn check_empty(options: &Settings, program: &Program, errors: &ErrorLog) -> Result<(), Stop> {
    if options.allows_no_classes {
        eprint!("No classfiles specified; output will have no warnings{LINE_END}");
        return Ok(());
    }
    let (class, message, line) = if program.path.has_app_entries() {
        let message = format!("No classes found to analyze in {}", program.path.description());
        ("edu.umd.cs.findbugs.NoClassesFoundToAnalyzeException", message, 304)
    } else {
        ("java.io.IOException", "No files to analyze could be opened".to_owned(), 302)
    };
    Err(io_exception(options, errors, JavaException::new(class, &message, &[]), line))
}

/// `line` is the one of `execute` that throws it or calls what does.
pub fn io_exception(options: &Settings, errors: &ErrorLog, e: JavaException, line: u32) -> Stop {
    uncaught(options, errors, e.called_by(&[&format!("{EXECUTE}{line})")]))
}

fn uncaught(options: &Settings, errors: &ErrorLog, e: JavaException) -> Stop {
    if !options.quiet {
        options.reports.iter().for_each(|_| eprint!("{}", errors.to_text()));
    }
    Stop::during_analysis(e.called_by(&EXECUTE_CALLERS), options.exit_code)
}

/// No detector is enabled. The original still writes its reports first.
pub fn no_passes() -> Stop {
    let thrown = "edu.umd.cs.findbugs.FindBugs2.analyzeApplication(FindBugs2.java:992)";
    let exception = JavaException::new("java.lang.AssertionError", "no analysis passes", &[thrown]);
    let exception = exception.called_by(&[&format!("{EXECUTE}309)")]);
    Stop::Uncaught(exception.called_by(&EXECUTE_CALLERS))
}

pub fn read_source_info(options: &Settings, errors: &ErrorLog) -> Result<SourceInfo, Stop> {
    const CREATE_CONTEXT: &str =
        "edu.umd.cs.findbugs.FindBugs2.createAnalysisContext(FindBugs2.java:896)";
    let Some(file) = &options.source_info_file else { return Ok(SourceInfo::default()) };
    let content = std::fs::read(file)
        .map_err(|e| JavaException::of_file(Path::new(file), &e, FRAMES_OF_READ));
    content
        .and_then(|content| SourceInfo::read(&String::from_utf8_lossy(&content)))
        .map_err(|e| io_exception(options, errors, e.called_by(&[CREATE_CONTEXT]), 241))
}

/// Java source files are not searched, and without any other path not even the JDK is.
pub fn check_paths(options: &Settings, errors: &ErrorLog) -> Result<(), Stop> {
    const FRAMES: [&str; 4] = [
        "edu.umd.cs.findbugs.classfile.impl.ClassPathImpl.lookupResource(ClassPathImpl.java:162)",
        "edu.umd.cs.findbugs.classfile.impl.ClassPathBuilder.build(ClassPathBuilder.java:280)",
        "edu.umd.cs.findbugs.FindBugs2.buildClassPath(FindBugs2.java:703)",
        "edu.umd.cs.findbugs.FindBugs2.execute(FindBugs2.java:245)",
    ];
    let Some(project) = options.projects.last() else { return Ok(()) };
    if project.files.iter().chain(&project.aux_entries).any(|path| !path.ends_with(".java")) {
        return Ok(());
    }
    let class = "edu.umd.cs.findbugs.classfile.ResourceNotFoundException";
    let cause = JavaException::new(class, "Resource not found: java/lang/Object.class", &FRAMES);
    Err(scan_failure(options, errors, cause))
}

pub fn load_error(options: &Settings, errors: &ErrorLog, e: io::Error) -> Stop {
    match e.get_ref().and_then(|e| e.downcast_ref::<BrokenFile>()) {
        Some(file) => scan_failure(options, errors, single_file_exception(file)),
        None => failure(e),
    }
}

fn scan_failure(options: &Settings, errors: &ErrorLog, cause: JavaException) -> Stop {
    let message = "IOException while scanning codebases";
    let exception = JavaException::new("java.io.IOException", message, &[&format!("{EXECUTE}311)")]);
    uncaught(options, errors, exception.caused_by(cause))
}

/// Something that does not happen to the original.
pub fn failure(e: impl std::fmt::Display) -> Stop {
    Stop::Exit(1, format!("spotbugs-rs: {e}\n"))
}
