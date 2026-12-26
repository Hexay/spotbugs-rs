//! Ways for a run to end before the analysis, and what the original prints then.

use chrono::Local;

use super::options::usage;
use crate::java::{JavaException, LINE_END};
use crate::report::MAIN_CALLERS;

#[derive(Debug, PartialEq, Eq)]
pub enum Stop {
    /// `FindBugs.showHelp`, after a log message such as `("SEVERE", "Unknown detector: X")`.
    Help(Option<(&'static str, String)>),
    /// Without the frames of `MAIN_CALLERS`.
    Uncaught(JavaException),
    /// Text for stderr.
    Exit(i32, String),
    /// Text for stdout.
    Done(String),
    /// The original could do it.
    Unsupported(String),
}

pub type Result<T> = std::result::Result<T, Stop>;

const SYNOPSIS: &str = "Usage: spotbugs [general options] -textui [command line options...] \
    [jar/zip/class files, directories...]";

pub const GENERAL_OPTIONS: [&str; 4] = [
    "General options:",
    "  -jvmArgs args    Pass args to JVM",
    "  -maxHeap size    Maximum Java heap size in megabytes (default=768)",
    "  -javahome <dir>  Specify location of JRE",
];

const MAIN: &str = "edu.umd.cs.findbugs.FindBugs2.main(FindBugs2.java:1222)";

/// Below `TextUICommandLine.handleOption`.
pub const SWITCH_CALLERS: [&str; 4] = [
    "edu.umd.cs.findbugs.config.CommandLine.parse(CommandLine.java:339)",
    "edu.umd.cs.findbugs.config.CommandLine.parse(CommandLine.java:301)",
    "edu.umd.cs.findbugs.FindBugs.processCommandLine(FindBugs.java:340)",
    MAIN,
];

/// Below `TextUICommandLine.handleOptionWithArgument`.
pub const ARGUMENT_CALLERS: [&str; 4] = [
    "edu.umd.cs.findbugs.config.CommandLine.parse(CommandLine.java:334)",
    "edu.umd.cs.findbugs.config.CommandLine.parse(CommandLine.java:301)",
    "edu.umd.cs.findbugs.FindBugs.processCommandLine(FindBugs.java:340)",
    MAIN,
];

/// Below `TextUICommandLine.configureEngine`.
pub const CONFIGURE_CALLERS: [&str; 2] =
    ["edu.umd.cs.findbugs.FindBugs.processCommandLine(FindBugs.java:354)", MAIN];

/// Below `CommandLine.parse` in the dry run.
pub const DRY_RUN_CALLERS: [&str; 3] = [
    "edu.umd.cs.findbugs.config.CommandLine.expandOptionFiles(CommandLine.java:185)",
    "edu.umd.cs.findbugs.FindBugs.processCommandLine(FindBugs.java:333)",
    MAIN,
];

impl Stop {
    /// An `IllegalArgumentException` while options are handled.
    pub fn rejected(message: String) -> Self {
        Self::Help(Some(("SEVERE", message)))
    }

    /// Adds frames to an uncaught exception.
    pub fn called_by(self, callers: &[&str]) -> Self {
        match self {
            Self::Uncaught(exception) => Self::Uncaught(exception.called_by(callers)),
            stop => stop,
        }
    }

    /// `checkExitCodeFail` and what follows it.
    pub fn during_analysis(exception: JavaException, has_exit_code: bool) -> Self {
        const ERROR_FLAG: i32 = 4;
        if has_exit_code {
            Self::Exit(ERROR_FLAG, trace(exception))
        } else {
            Self::Uncaught(exception)
        }
    }

    /// Prints what the original prints and returns the exit code.
    pub fn report(self) -> i32 {
        match self {
            Self::Help(message) => {
                if let Some((level, text)) = message {
                    log(level, "processCommandLine", &text);
                }
                log("WARNING", "showSynopsis", SYNOPSIS);
                print!("{}{LINE_END}{}", GENERAL_OPTIONS.join(LINE_END), usage());
                1
            }
            Self::Uncaught(exception) => {
                eprint!("Exception in thread \"main\" {}", trace(exception));
                1
            }
            Self::Exit(code, message) => {
                eprint!("{message}");
                code
            }
            Self::Done(text) => {
                print!("{text}");
                0
            }
            Self::Unsupported(reason) => {
                eprintln!("spotbugs-rs: {reason}");
                2
            }
        }
    }
}

fn trace(exception: JavaException) -> String {
    exception.called_by(&MAIN_CALLERS).stack_trace()
}

/// A record of `java.util.logging`'s `SimpleFormatter`, logged by a method of `class`.
pub fn log_as(level: &str, class: &str, method: &str, message: &str) {
    let time = Local::now().format("%b %d, %Y %-I:%M:%S %p");
    eprint!("{time} edu.umd.cs.findbugs.{class} {method}{LINE_END}{level}: {message}{LINE_END}");
}

fn log(level: &str, method: &str, message: &str) {
    log_as(level, "FindBugs", method, message);
}
