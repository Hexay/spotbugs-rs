//! Port of `workflow/UnionResults`: `unionBugs`.

use std::collections::HashSet;

use super::collection::Collection;
use super::command_line::{CommandLine, Given};
use super::Run;
use crate::cli::options::{option, Form};
use crate::cli::Stop;
use crate::java::{JavaException, LINE_END};

const COMMAND_LINE: CommandLine = CommandLine {
    usage: "Usage: edu.umd.cs.findbugs.workflow.UnionResults [options] [<results1> <results2> ... <resultsn>] ",
    options: &[
        option("-withMessages", Form::Switch, "Generated XML should contain msgs for external processing"),
        option("-output", Form::WithArgument("outputFile"), "File in which to store combined results"),
    ],
    unlisted: &[],
    files: 1..=i32::MAX as usize,
    callers: &["edu.umd.cs.findbugs.workflow.UnionResults.main(UnionResults.java:133)"],
};

#[derive(Default)]
struct Union {
    result: Option<Collection>,
    hashes: HashSet<String>,
}

fn frame(method: &str, line: u32) -> String {
    format!("edu.umd.cs.findbugs.workflow.UnionResults.{method}(UnionResults.java:{line})")
}

pub fn main(run: &Run, args: &[String]) -> Result<i32, Stop> {
    let mut has_messages = false;
    let mut output = None;
    let files = COMMAND_LINE.parse(run, args, |given| {
        match given {
            Given::Switch(..) => has_messages = true,
            Given::Option(_, file) => output = Some(file),
        }
        Ok(())
    })?;
    let mut union = Union::default();
    union.add_files(run, files).map_err(|stop| stop.called_by(&[&frame("main", 139)]))?;
    let Some(mut result) = union.result else {
        return Err(Stop::Exit(1, format!("No files successfully read{LINE_END}")));
    };
    result.has_messages = has_messages;
    result.save(run, output, &frame("main", if output.is_some() { 151 } else { 149 }))?;
    Ok(0)
}

impl Union {
    /// `iterateArguments`
    fn add_files(&mut self, run: &Run, files: &[String]) -> Result<(), Stop> {
        for file in files {
            if file.ends_with(".txt") {
                self.result.get_or_insert_with(|| Collection::new(run).without_bugs());
                let list = std::fs::read(file).unwrap_or_default();
                let list: Vec<String> =
                    String::from_utf8_lossy(&list).lines().map(str::to_owned).collect();
                self.add_files(run, &list)
                    .map_err(|stop| stop.called_by(&[&frame("iterateArguments", 165)]))?;
                if let Some(result) = &mut self.result {
                    // The original adds the result to itself.
                    let stats = result.stats.clone();
                    result.stats.add_stats(&stats);
                    recompute(result);
                }
                continue;
            }
            match Collection::load(run, Some(file)) {
                Ok(more) => self
                    .merge(more)
                    .map_err(|stop| stop.called_by(&[&frame("iterateArguments", 172)]))?,
                Err(error) if error.exception.class().starts_with("java.lang.") => {
                    return Err(error.uncaught(&frame("iterateArguments", 168)));
                }
                Err(_) => eprint!("Trouble reading/parsing {file}{LINE_END}"),
            }
        }
        Ok(())
    }

    fn merge(&mut self, more: Collection) -> Result<(), Stop> {
        let result = self.result.get_or_insert_with(|| more.without_bugs());
        for mut bug in more.bugs {
            if !self.hashes.insert(bug.instance_hash()) {
                continue;
            }
            // Meant for bugs without versions, but what is gone since the first version looks alike.
            if bug.history.first == 0 && bug.history.last == 0 {
                bug.history.first = result.sequence;
                if bug.history.is_impossible() {
                    return Err(impossible_versions(result.sequence));
                }
            }
            result.add_unchanged(bug);
        }
        result.stats.add_stats(&more.stats);
        result.project.add_all(&more.project);
        more.errors.iter().for_each(|error| result.errors.add(error.clone()));
        recompute(result);
        Ok(())
    }
}

fn recompute(result: &mut Collection) {
    result.stats.packages.borrow().values().for_each(|package| package.borrow_mut().recompute());
    result.stats.recompute_from_components();
}

fn impossible_versions(first: i64) -> Stop {
    let frames = [
        "edu.umd.cs.findbugs.BugInstance.setFirstVersion(BugInstance.java:2319)",
        "edu.umd.cs.findbugs.SortedBugCollection.add(SortedBugCollection.java:951)",
        "edu.umd.cs.findbugs.SortedBugCollection.add(SortedBugCollection.java:227)",
        &frame("merge", 109),
    ];
    let class = "java.lang.IllegalArgumentException";
    Stop::Uncaught(JavaException::new(class, &format!("{first}..0"), &frames))
}
