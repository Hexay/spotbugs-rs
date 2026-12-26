//! Port of `workflow/SetBugDatabaseInfo`: `setBugDatabaseInfo`.

use std::collections::{HashMap, HashSet};

use super::collection::Collection;
use super::command_line::{CommandLine, Given};
use super::source_dirs::find_source_dirs;
use super::when::Versions;
use super::Run;
use crate::cli::options::{option, Form};
use crate::cli::Stop;
use crate::filter::Filter;
use crate::java::{parse_date, JavaException, LINE_END};

use Form::{Switch, WithArgument};

const COMMAND_LINE: CommandLine = CommandLine {
    usage: "Usage: <cmd>  [options] [<oldData> [<newData>]]",
    options: &[
        option("-name", WithArgument("name"), "set name for (last) revision"),
        option("-projectName", WithArgument("name"), "set name for project"),
        option("-timestamp", WithArgument("when"), "set timestamp for (last) revision"),
        option("-resetSource", Switch, "remove all source search paths"),
        option("-resetProject", Switch, "remove all source search paths, analysis and auxiliary classpath entries"),
        option("-source", WithArgument("directory"), "Add this directory to the source search path"),
        option("-purgeStats", Switch, "purge/delete information about sizes of analyzed class files"),
        option("-purgeClassStats", Switch, "purge/delete information about sizes of analyzed class files, but retain class stats"),
        option("-purgeMissingClasses", Switch, "purge list of missing classes"),
        option("-findSource", WithArgument("directory"), "Find and add all relevant source directions contained within this directory"),
        option("-suppress", WithArgument("filter file"), "Suppress warnings matched by this file (replaces previous suppressions)"),
        option("-lastVersion", WithArgument("version"), "Trim the history to just include just the specified version"),
        option("-withMessages", Switch, "Add bug descriptions"),
    ],
    unlisted: &[],
    files: 0..=2,
    callers: &["edu.umd.cs.findbugs.workflow.SetBugDatabaseInfo.main(SetBugDatabaseInfo.java:148)"],
};

#[derive(Default)]
struct Options<'a> {
    switches: HashSet<&'static str>,
    /// By option. The last value counts.
    values: HashMap<&'static str, &'a str>,
    timestamp: i64,
    source_dirs: Vec<String>,
    searched_dirs: Vec<String>,
}

fn main_frame(line: u32) -> String {
    format!("edu.umd.cs.findbugs.workflow.SetBugDatabaseInfo.main(SetBugDatabaseInfo.java:{line})")
}

pub fn main(run: &Run, args: &[String]) -> Result<i32, Stop> {
    let mut options = Options::default();
    let files = COMMAND_LINE.parse(run, args, |given| options.handle(given))?;
    let line = if files.is_empty() { 155 } else { 153 };
    let mut collection = Collection::load(run, files.first().map(String::as_str))
        .map_err(|error| error.uncaught(&main_frame(line)))?;
    options.apply_to(&mut collection)?;
    if !options.searched_dirs.is_empty() {
        let dirs = find_source_dirs(&collection, &options.searched_dirs);
        for dir in dirs.map_err(|error| Stop::Unsupported(error.to_string()))? {
            collection.project.find_source_dir(&dir);
            if files.len() > 1 {
                print!("Found {dir}{LINE_END}");
            }
        }
    }
    collection.save(run, files.get(1).map(String::as_str), &main_frame(262))?;
    Ok(0)
}

impl<'a> Options<'a> {
    fn handle(&mut self, given: Given<'a>) -> Result<(), Stop> {
        match given {
            Given::Switch(name, _) => {
                self.switches.insert(name);
            }
            Given::Option("-source", dir) => self.source_dirs.push(dir.to_owned()),
            Given::Option("-findSource", dir) => self.searched_dirs.push(dir.to_owned()),
            Given::Option("-timestamp", when) => {
                self.timestamp = parse_date(when).ok_or_else(|| {
                    let frames = [
                        "java.base/java.util.Date.parse(Date.java:616)",
                        "edu.umd.cs.findbugs.workflow.SetBugDatabaseInfo$SetInfoCommandLine.handleOptionWithArgument(SetBugDatabaseInfo.java:129)",
                    ];
                    let class = "java.lang.IllegalArgumentException";
                    Stop::Uncaught(JavaException::new(class, "", &frames))
                })?;
            }
            Given::Option(name, value) => {
                self.values.insert(name, value);
            }
        }
        Ok(())
    }

    fn apply_to(&self, collection: &mut Collection) -> Result<(), Stop> {
        let is_on = |name| self.switches.contains(name);
        if let Some(name) = self.values.get("-name") {
            collection.release = (*name).to_owned();
        }
        if let Some(name) = self.values.get("-projectName") {
            collection.project.name = Some((*name).to_owned());
        }
        if self.timestamp != 0 {
            collection.timestamp = self.timestamp;
        }
        collection.has_messages = is_on("-withMessages");
        if let Some(file) = self.values.get("-suppress") {
            const PARSE: &str = "edu.umd.cs.findbugs.filter.Filter.parseFilter(Filter.java:123)";
            let filter = Filter::read(file);
            collection.project.suppressions =
                Some(filter.map_err(|e| Stop::Uncaught(e.called_by(&[PARSE, &main_frame(171)])))?);
        }
        let project = &mut collection.project;
        if is_on("-resetProject") {
            project.files.clear();
            project.aux_entries.clear();
        }
        if is_on("-resetProject") || is_on("-resetSource") {
            project.source_dirs.clear();
        }
        self.source_dirs.iter().for_each(|dir| project.find_source_dir(dir));
        if is_on("-purgeStats") {
            collection.stats.packages.borrow_mut().clear();
        }
        if is_on("-purgeClassStats") {
            collection.stats.clear_classes();
        }
        if is_on("-purgeMissingClasses") {
            collection.errors.missing_classes.clear();
        }
        if let Some(when) = self.values.get("-lastVersion") {
            let versions = Versions::new(collection, collection);
            let last = versions.number_or_none(Some(when), true);
            let last = last.map_err(|stop| stop.called_by(&[&main_frame(197)]))?;
            collection.return_to(last, &main_frame(200))?;
        }
        Ok(())
    }
}
