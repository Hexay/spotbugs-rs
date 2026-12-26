//! Port of `workflow/Update`: `computeBugHistory`.

use std::path::Path;

use super::collection::Collection;
use super::command_line::{parse_int, CommandLine, Given};
use super::matching::Rules;
use super::merge::merge_collections;
use super::sloppy::Renames;
use super::Run;
use crate::bugs::{BugInstance, VISIBLE_RANK_MAX};
use crate::cli::options::{option, Form};
use crate::cli::Stop;
use crate::java::{JavaException, LINE_END};
use crate::project::java_path;

use Form::{Switch, WithArgument};

const COMMAND_LINE: CommandLine = CommandLine {
    usage: "Usage: edu.umd.cs.findbugs.workflow.Update [options]  data1File data2File data3File ... ",
    options: &[
        option("-overrideRevisionNames", Switch, "override revision names for each version with names computed filenames"),
        option("-noPackageMoves", Switch, "if a class seems to have moved from one package to another, treat warnings in that class as two separate warnings"),
        option("-noResurrections", Switch, "if an issue had been detected in two versions but not in an intermediate version, record as two separate issues"),
        option("-preciseMatch", Switch, "require bug patterns to match precisely"),
        option("-precisePriorityMatch", Switch, "only consider two warnings to be the same if their priorities match exactly"),
        option("-sloppyMatch", Switch, "very relaxed matching of bugs"),
        option("-output", WithArgument("output file"), "explicit filename for merged results (standard out used if not specified)"),
        option("-maxRank", WithArgument("max rank"), "maximum rank for issues to store"),
        option("-quiet", Switch, "don't generate any output to standard out unless there is an error"),
        option("-useAnalysisTimes", Switch, "use analysis timestamp rather than code timestamp in history"),
        option("-withMessages", Switch, "Add bug description"),
        option("-onlyMostRecent", WithArgument("number"), "only use the last # input files"),
    ],
    unlisted: &[],
    files: 1..=i32::MAX as usize,
    callers: &["edu.umd.cs.findbugs.workflow.Update.doit(Update.java:412)", MAIN],
};

const MAIN: &str = "edu.umd.cs.findbugs.workflow.Update.main(Update.java:405)";

struct Update<'a> {
    run: &'a Run,
    rules: Rules,
    overrides_names: bool,
    uses_analysis_times: bool,
    has_messages: bool,
    is_verbose: bool,
    max_rank: i32,
    most_recent: i32,
    output: Option<&'a str>,
}

fn frame(method: &str, line: u32) -> String {
    format!("edu.umd.cs.findbugs.workflow.Update.{method}(Update.java:{line})")
}

pub fn main(run: &Run, args: &[String]) -> Result<i32, Stop> {
    let mut update = Update {
        run,
        rules: Rules::default(),
        overrides_names: false,
        uses_analysis_times: false,
        has_messages: false,
        is_verbose: true,
        max_rank: VISIBLE_RANK_MAX,
        most_recent: -1,
        output: None,
    };
    let files = COMMAND_LINE.parse(run, args, |given| update.handle(given))?;
    update.is_verbose &= update.output.is_some();
    let merged = update.merge(args, args.len() - files.len());
    merged.map_err(|stop| stop.called_by(&[MAIN]))?;
    Ok(0)
}

impl<'a> Update<'a> {
    fn handle(&mut self, given: Given<'a>) -> Result<(), Stop> {
        let number = |value, line| {
            let handler = "Update$UpdateCommandLine.handleOptionWithArgument";
            parse_int(value, &format!("edu.umd.cs.findbugs.workflow.{handler}(Update.java:{line})"))
        };
        match given {
            Given::Switch(name, part) => {
                let is_on = part.is_empty() || part.eq_ignore_ascii_case("true");
                match name {
                    "-overrideRevisionNames" => self.overrides_names = is_on,
                    "-noPackageMoves" => self.rules.keeps_packages = is_on,
                    "-noResurrections" => self.rules.resurrects_nothing = is_on,
                    "-preciseMatch" => self.rules.is_precise = true,
                    "-sloppyMatch" => self.rules.is_sloppy = true,
                    "-precisePriorityMatch" => self.rules.compares_priority = true,
                    "-quiet" => self.is_verbose = false,
                    "-useAnalysisTimes" => self.uses_analysis_times = true,
                    _ => self.has_messages = true,
                }
            }
            Given::Option("-output", file) => self.output = Some(file),
            Given::Option("-maxRank", value) => self.max_rank = number(value, 155)?,
            Given::Option(_, value) => self.most_recent = number(value, 157)?,
        }
        Ok(())
    }

    fn say(&self, text: &str) {
        if self.is_verbose {
            print!("{text}{LINE_END}");
        }
    }

    /// `doit`
    fn merge(&self, args: &[String], first: usize) -> Result<(), Stop> {
        let most_recent = usize::try_from(self.most_recent).unwrap_or(0);
        let first = if most_recent > 0 { first.max(args.len().saturating_sub(most_recent)) } else { first };
        let first_parts = path_parts(&args[first]);
        let shared = args[first + 1..].iter().map(|file| {
            let parts = path_parts(file);
            first_parts.iter().zip(parts).take_while(|(a, b)| *a == b).count()
        });
        let mut prefix = shared.min().unwrap_or(first_parts.len());

        let (mut merged, next) = self.read_first(args, first)?;
        if self.overrides_names || merged.release.is_empty() {
            if prefix >= first_parts.len() {
                prefix = first_parts.len() - 1;
            }
            merged.release = first_parts[prefix].to_owned();
            if self.uses_analysis_times {
                merged.timestamp = merged.analysis_timestamp;
            }
        }
        if merged.bugs.iter().any(|bug| bug.history.is_impossible()) {
            return Err(Stop::Unsupported("Illegal Version range".to_owned()));
        }
        self.discard_unwanted(&mut merged);
        for file in &args[next..] {
            self.say(&format!("Merging {file}"));
            if is_empty(file) {
                self.say(&format!("Empty input file: {}", java_path(Path::new(file)).display()));
                continue;
            }
            let mut new = self.read_next(file)?;
            if self.overrides_names || new.release.is_empty() {
                let parts = path_parts(file);
                let name = parts.get(prefix).ok_or_else(|| missing_index(prefix, parts.len(), 506))?;
                new.release = (*name).to_owned();
            }
            if self.uses_analysis_times {
                new.timestamp = new.analysis_timestamp;
            }
            self.discard_unwanted(&mut new);
            merged = merge_collections(&merged, new, &self.rules)
                .map_err(|stop| stop.called_by(&[&frame("doit", 513)]))?;
        }
        merged.has_messages = self.has_messages;
        if let Some(file) = self.output {
            self.say(&format!("Writing {file}"));
        }
        merged.save(self.run, self.output, &frame("doit", 544))
    }

    /// Skips what cannot be read. Also returns the index after it.
    fn read_first(&self, args: &[String], first: usize) -> Result<(Collection, usize), Stop> {
        self.say(&format!("Starting with {}", args[first]));
        let mut index = first;
        loop {
            let error = loop {
                let Some(file) = args.get(index) else {
                    break missing_index(index, args.len(), 445);
                };
                if !is_empty(file) {
                    match Collection::load(self.run, Some(file)) {
                        Ok(collection) => return Ok((collection, index + 1)),
                        Err(error) => break error.uncaught(&frame("doit", 447)),
                    }
                }
                self.say(&format!("Empty input file: {}", java_path(Path::new(file)).display()));
                index += 1;
            };
            if self.is_verbose {
                let Stop::Uncaught(exception) = error else { return Err(error) };
                // The name of the last file is still known when there is no other one.
                let file = args.get(index).unwrap_or(&args[args.len() - 1]);
                let trace = self.run.trace(exception.called_by(&[MAIN]));
                print!("Error reading {file}{LINE_END}{trace}");
            }
            index += 1;
            if index >= args.len() {
                return Err(missing_index(index, args.len(), 454));
            }
        }
    }

    fn read_next(&self, file: &str) -> Result<Collection, Stop> {
        Collection::load(self.run, Some(file)).map_err(|error| {
            let Stop::Uncaught(cause) = error.uncaught(&frame("doit", 502)) else {
                return Stop::Unsupported(format!("Error parsing {file}"));
            };
            let is_syntax = cause.class() == "org.dom4j.DocumentException";
            let (class, line) = if is_syntax {
                ("org.dom4j.DocumentException", 522)
            } else {
                ("java.io.IOException", 515)
            };
            let message = format!("Error parsing {file}");
            let exception =
                JavaException::new(class, &message, &[&frame("doit", line)]).caused_by(cause);
            if self.is_verbose {
                eprint!("{}", self.run.trace(exception.clone().called_by(&[MAIN])));
            }
            Stop::Uncaught(exception)
        })
    }

    fn discard_unwanted(&self, collection: &mut Collection) {
        collection.bugs.retain(|bug| bug.rank() <= self.max_rank);
        if self.rules.is_sloppy {
            let renames = Renames::default();
            let mut unique: Vec<BugInstance> = Vec::new();
            collection.bugs.retain(|bug| {
                let place = unique.binary_search_by(|other| renames.compare_sloppily(other, bug));
                place.map_or_else(|place| unique.insert(place, bug.clone()), |_| ());
                place.is_err()
            });
        }
    }
}

/// `getFilePathParts`
fn path_parts(path: &str) -> Vec<&str> {
    let mut parts: Vec<&str> = path.split(std::path::MAIN_SEPARATOR).collect();
    while parts.len() > 1 && parts.last() == Some(&"") {
        parts.pop();
    }
    parts
}

fn is_empty(file: &str) -> bool {
    std::fs::metadata(file).map_or(true, |file| file.len() == 0)
}

fn missing_index(index: usize, len: usize, line: u32) -> Stop {
    let message = format!("Index {index} out of bounds for length {len}");
    let class = "java.lang.ArrayIndexOutOfBoundsException";
    Stop::Uncaught(JavaException::new(class, &message, &[&frame("doit", line)]))
}
