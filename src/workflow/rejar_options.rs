//! The options of `rejarForAnalysis`.

use super::command_line::{parse_int, CommandLine, Given};
use super::finder::Finder;
use crate::cli::options::{option, Form};
use crate::cli::Stop;

pub const COMMAND_LINE: CommandLine = CommandLine {
    usage: "Usage: edu.umd.cs.findbugs.workflow.RejarClassesForAnalysis [options] [<jarFile>+] ",
    options: &[
        option("-analyzeOnly", Form::Switch, "only read the jars files and analyze them; don't produce new jar files"),
        option("-maxAge", Form::WithArgument("days"), "maximum age in days (ignore jar files older than this)"),
        option("-inputFileList", Form::WithArgument("filename"), "text file containing names of jar files"),
        option("-auxFileList", Form::WithArgument("filename"), "text file containing names of jar files for aux class path"),
        option("-maxClasses", Form::WithArgument("num"), "maximum number of classes per analysis*.jar file"),
        option("-outputDir", Form::WithArgument("dir"), "directory for the generated jar files"),
        option("-ignoreTimestamps", Form::Switch, "ignore timestamps on zip entries; use first version found"),
        option("-prefix", Form::WithArgument("class name prefix"),
            "comma separated list of class name prefixes that should be analyzed (e.g., edu.umd.cs.)"),
        option("-exclude", Form::WithArgument("class name prefix"),
            "comma separated list of class name prefixes that should be  excluded from both analyze and auxiliary jar files (e.g., java.)"),
        option("-excludePattern", Form::WithArgument("class name pattern(s)"),
            "comma separated list of regular expressions; all classes matching them are excluded"),
    ],
    unlisted: &[],
    files: 0..=i32::MAX as usize,
    callers: &["edu.umd.cs.findbugs.workflow.RejarClassesForAnalysis.main(RejarClassesForAnalysis.java:297)"],
};

const MILLIS_PER_DAY: i64 = 24 * 60 * 60 * 1000;

pub struct Options {
    pub max_classes: i32,
    pub output_dir: Option<String>,
    pub prefixes: Option<String>,
    pub excluded_prefixes: Option<String>,
    pub excluded_patterns: Option<Finder>,
    pub input_list: Option<String>,
    pub aux_list: Option<String>,
    pub oldest: Option<i64>,
    pub only_analyzes: bool,
    pub ignores_times: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            max_classes: 29_999,
            output_dir: None,
            prefixes: None,
            excluded_prefixes: None,
            excluded_patterns: None,
            input_list: None,
            aux_list: None,
            oldest: None,
            only_analyzes: false,
            ignores_times: false,
        }
    }
}

impl Options {
    pub fn set(&mut self, given: Given) -> Result<(), Stop> {
        const HANDLER: &str = "$RejarClassesForAnalysisCommandLine.handleOptionWithArgument";
        match given {
            Given::Switch("-analyzeOnly", _) => self.only_analyzes = true,
            Given::Switch(..) => self.ignores_times = true,
            Given::Option("-prefix", value) => self.prefixes = Some(value.to_owned()),
            Given::Option("-exclude", value) => self.excluded_prefixes = Some(value.to_owned()),
            Given::Option("-inputFileList", value) => self.input_list = Some(value.to_owned()),
            Given::Option("-auxFileList", value) => self.aux_list = Some(value.to_owned()),
            Given::Option("-excludePattern", value) => {
                self.excluded_patterns = Some(Finder::of_list(value)?);
            }
            Given::Option("-maxClasses", value) => {
                self.max_classes = parse_int(value, &frame_of(HANDLER, 193))?;
            }
            Given::Option("-outputDir", value) => self.output_dir = Some(value.to_owned()),
            Given::Option("-maxAge", value) => {
                let days = parse_int(value, &frame_of(HANDLER, 195))?;
                let now = chrono::Utc::now().timestamp_millis();
                self.oldest = Some(now - MILLIS_PER_DAY * i64::from(days));
            }
            Given::Option(..) => {}
        }
        Ok(())
    }
}

pub fn frame_of(method: &str, line: u32) -> String {
    let class = "edu.umd.cs.findbugs.workflow.RejarClassesForAnalysis";
    format!("{class}{method}(RejarClassesForAnalysis.java:{line})")
}

/// `String.split(",")` drops empty parts at the end, but not a text that is empty itself.
pub fn has_prefix(prefixes: &str, name: &str) -> bool {
    let kept = prefixes.trim_end_matches(',');
    if kept.is_empty() {
        return prefixes.is_empty();
    }
    kept.split(',').any(|prefix| name.starts_with(prefix))
}
