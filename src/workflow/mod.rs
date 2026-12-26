//! Ports of the programs in the package `workflow` and of other `main` methods that work on reports.

/// Replaces the one of Rust in this module: Java does not print in UTF-8.
macro_rules! print {
    ($($argument:tt)*) => { crate::java::system_out(&format!($($argument)*)) };
}

mod add_messages;
mod churn;
mod class_text;
mod collection;
mod command_line;
mod copy_source;
mod dispatch;
mod dom;
mod filter_bugs;
mod filter_options;
mod finder;
mod insensitive;
mod lines;
mod list_info;
mod matching;
mod merge;
mod mine_history;
mod missing;
mod obfuscate;
mod package_stats;
mod print_bugs;
mod print_class;
mod read;
mod read_error;
mod rejar;
mod rejar_options;
mod rejar_write;
mod set_info;
mod sloppy;
mod source_dirs;
mod start;
mod stats;
mod syntax_error;
mod treemap;
mod union;
mod update;
mod when;
mod write;
mod xpath1;
mod xpath_find;

use std::path::PathBuf;
use std::time::Instant;

use crate::classpath::use_jdk;
use crate::cli::{Launch, Stop};
use crate::engine::java_versions;
use crate::java::JavaException;

pub use start::{start, Start};

/// `main` of a class. Returns the exit code.
type Main = fn(&Run, &[String]) -> Result<i32, Stop>;

/// The JVM that would run the original.
struct JavaVersions {
    version: String,
    vm_version: String,
}

/// What the original knows without its arguments.
struct Run {
    java: JavaVersions,
    java_home: PathBuf,
    started: Instant,
    /// The frames below `main`.
    callers: &'static [&'static str],
}

impl Run {
    fn new(launch: &Launch, callers: &'static [&'static str]) -> Result<Self, Stop> {
        let home = launch.java_home();
        let home = home.ok_or_else(|| Stop::Unsupported("no JDK found; set JAVA_HOME".to_owned()))?;
        use_jdk(&home);
        let (version, vm_version) = java_versions(&home)?;
        let java = JavaVersions { version, vm_version };
        Ok(Self { java, java_home: home, started: Instant::now(), callers })
    }

    /// `printStackTrace` for an exception with the frames down to `main`.
    fn trace(&self, exception: JavaException) -> String {
        exception.called_by(self.callers).stack_trace()
    }

    fn finish(&self, result: Result<i32, Stop>) -> i32 {
        result.unwrap_or_else(|stop| match stop {
            Stop::Uncaught(exception) => {
                eprint!("Exception in thread \"main\" {}", self.trace(exception));
                1
            }
            stop => stop.report(),
        })
    }
}
