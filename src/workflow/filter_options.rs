//! Port of the options in `workflow/Filter`.

use std::collections::{HashMap, HashSet};

use super::collection::Collection;
use super::command_line::{parse_int, CommandLine, Given};
use super::finder::Finder;
use super::lines::read_lines;
use super::Run;
use crate::bugs::Catalog;
use crate::cli::options::{option, Form};
use crate::cli::Stop;
use crate::filter::Filter;
use crate::java::JavaException;

use Form::{Switch, WithArgument, WithPart};

const TRUTH: Form = WithPart("truth");
const WHEN: Form = WithArgument("when");
const FILTER_FILE: Form = WithArgument("filter file");

pub const COMMAND_LINE: CommandLine = CommandLine {
    usage: "Usage: edu.umd.cs.findbugs.workflow.Filter [options] [<orig results> [<new results>]] ",
    options: &[
        option("-not", Switch, "reverse (all) switches for the filter"),
        option("-knownSource", WithPart("trurh"), "Only issues that have known source locations"),
        option("-withSource", TRUTH, "only warnings for which source is available"),
        option("-hashChanged", TRUTH, "only warnings for which the stored hash is not the same as the calculated hash"),
        option("-excludeBugs", WithArgument("baseline bug collection"), "exclude bugs already contained in the baseline bug collection"),
        option("-exclude", FILTER_FILE, "exclude bugs matching given filter"),
        option("-include", FILTER_FILE, "include only bugs matching given filter"),
        option("-annotation", WithArgument("text"), "allow only warnings containing this text in a user annotation"),
        option("-withMessages", TRUTH, "generated XML should contain textual messages"),
        option("-maxDuration", WithArgument("# versions"), "only issues present in at most this many versions"),
        option("-after", WHEN, "allow only warnings that first occurred after this version"),
        option("-before", WHEN, "allow only warnings that first occurred before this version"),
        option("-first", WHEN, "allow only warnings that first occurred in this version"),
        option("-last", WHEN, "allow only warnings that last occurred in this version"),
        option("-trimToVersion", WHEN, "trim bug collection to exclude information about versions after this one"),
        option("-fixed", WHEN, "allow only warnings that last occurred in the previous version (clobbers last)"),
        option("-present", WHEN, "allow only warnings present in this version"),
        option("-absent", WHEN, "allow only warnings absent in this version"),
        option("-maybeMutated", WHEN, "allow only warnings that might have mutated/fixed/born in this version"),
        option("-hasField", TRUTH, "allow only warnings that are annotated with a field"),
        option("-hasLocal", TRUTH, "allow only warnings that are annotated with a local variable"),
        option("-active", TRUTH, "allow only warnings alive in the last sequence number"),
        option("-applySuppression", Switch, "exclude warnings that match the suppression filter"),
        option("-purgeHistory", Switch, "remove all version history"),
        option("-sloppyUnique", TRUTH, "select only issues thought to be unique by the sloppy bug comparator "),
        option("-introducedByChange", TRUTH, "allow only warnings introduced by a change of an existing class"),
        option("-removedByChange", TRUTH, "allow only warnings removed by a change of a persisting class"),
        option("-newCode", TRUTH, "allow only warnings introduced by the addition of a new class"),
        option("-removedCode", TRUTH, "allow only warnings removed by removal of a class"),
        option("-priority", WithArgument("level"), "allow only warnings with this priority or higher"),
        option("-confidence", WithArgument("level"), "allow only warnings with this confidence or higher"),
        option("-maxRank", WithArgument("rank"), "allow only warnings with this rank or lower"),
        option("-notAProblem", TRUTH, "Only issues with a consensus view that they are not a problem"),
        option("-shouldFix", TRUTH, "Only issues with a consensus view that they should be fixed"),
        option("-class", WithArgument("pattern"), "allow only bugs whose primary class name matches this pattern"),
        option("-calls", WithArgument("pattern"), "allow only bugs that involve a call to a method that matches this pattern (matches with method class or name)"),
        option("-bugPattern", WithArgument("pattern"), "allow only bugs whose type matches this pattern"),
        option("-category", WithArgument("category"), "allow only warnings with a category that starts with this string"),
        option("-dontUpdateStats", Switch, "used when withSource is specified to only update bugs, not the class and package stats"),
        option("-hashes", WithArgument("hash file"), "only bugs with instance hashes contained in the hash file"),
    ],
    unlisted: &["-sloppyUnique", "-priority"],
    files: 0..=2,
    callers: &["edu.umd.cs.findbugs.workflow.Filter.main(Filter.java:695)"],
};

pub struct Options {
    /// By option.
    switches: HashMap<&'static str, bool>,
    /// The options that name a version.
    versions: HashMap<&'static str, String>,
    pub priority: i32,
    pub max_rank: i32,
    pub duration: i32,
    /// Empty for all.
    pub categories: HashSet<String>,
    pub class: Option<Finder>,
    pub calls: Option<Finder>,
    pub kind: Option<Finder>,
    pub include: Vec<Filter>,
    pub exclude: Vec<Filter>,
    pub excluded_hashes: HashSet<String>,
    pub hashes: Option<HashSet<String>>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            switches: HashMap::new(),
            versions: HashMap::new(),
            priority: 3,
            max_rank: i32::MAX,
            duration: 0,
            categories: HashSet::new(),
            class: None,
            calls: None,
            kind: None,
            include: Vec::new(),
            exclude: Vec::new(),
            excluded_hashes: HashSet::new(),
            hashes: None,
        }
    }
}

impl Options {
    pub fn is_on(&self, name: &str) -> bool {
        self.switches.get(name) == Some(&true)
    }

    /// What a switch asks for, if it is given.
    pub fn wanted(&self, name: &str) -> Option<bool> {
        self.switches.get(name).copied()
    }

    pub fn version(&self, name: &str) -> Option<&str> {
        self.versions.get(name).map(String::as_str)
    }

    pub fn handle(&mut self, run: &Run, given: Given) -> Result<(), Stop> {
        let (name, value) = match given {
            Given::Switch(name, part) => {
                self.switches.insert(name, part.is_empty() || part.eq_ignore_ascii_case("true"));
                return Ok(());
            }
            Given::Option(name, value) => (name, value),
        };
        match name {
            "-priority" | "-confidence" => self.priority = parse_priority(value, &handler(550))?,
            "-maxRank" => self.max_rank = parse_int(value, &handler(554))?,
            "-maxDuration" => self.duration = parse_int(value, &handler(564))?,
            "-category" => self.categories.extend(categories(value)),
            "-class" => self.class = Some(Finder::of_list(value)?),
            "-calls" => self.calls = Some(Finder::of_list(value)?),
            "-bugPattern" => self.kind = Some(Finder::new(value)?),
            // Reports have no user annotations any more.
            "-annotation" => {}
            "-excludeBugs" => self.excluded_hashes.extend(read_hashes_of_report(run, value)?),
            "-include" => self.include.push(read_filter(value, 593)?),
            "-exclude" => self.exclude.push(read_filter(value, 599)?),
            "-hashes" => {
                let lines = read_lines(value, |cause| {
                    let message = format!("Error reading hashes from {value}");
                    JavaException::new("java.lang.RuntimeException", &message, &[&handler(614)])
                        .caused_by(cause.called_by(&[&handler(605)]))
                })?;
                self.hashes = Some(lines.into_iter().collect());
            }
            _ => {
                self.versions.insert(name, value.to_owned());
            }
        }
        Ok(())
    }
}

fn handler(line: u32) -> String {
    format!("edu.umd.cs.findbugs.workflow.Filter$FilterCommandLine.handleOptionWithArgument(Filter.java:{line})")
}

/// `Filter.parsePriority`: also takes several letters or digits in this order.
fn parse_priority(value: &str, caller: &str) -> Result<i32, Stop> {
    let index = " HMLE".find(value).or_else(|| " 1234".find(value));
    index.map(|index| index as i32).ok_or_else(|| {
        let message = format!("Bad priority: {value}");
        let frames = ["edu.umd.cs.findbugs.workflow.Filter.parsePriority(Filter.java:681)", caller];
        Stop::Uncaught(JavaException::new("java.lang.IllegalArgumentException", &message, &frames))
    })
}

/// Unknown ones are ignored.
fn categories(value: &str) -> impl Iterator<Item = String> + '_ {
    value.split([',', '|']).filter_map(|name| {
        let mut all = Catalog::get().categories();
        let found = all.find(|(category, abbrev)| *category == name || *abbrev == Some(name));
        found.map(|(category, _)| category.to_owned())
    })
}

fn read_filter(file: &str, line: u32) -> Result<Filter, Stop> {
    Filter::read(file).map_err(|e| Stop::Uncaught(e.called_by(&[&handler(line)])))
}

/// `ExcludingHashesBugReporter.addToExcludedInstanceHashes`
fn read_hashes_of_report(run: &Run, file: &str) -> Result<HashSet<String>, Stop> {
    const READER: &str = "edu.umd.cs.findbugs.ExcludingHashesBugReporter.addToExcludedInstanceHashes(ExcludingHashesBugReporter.java:56)";
    match Collection::load(run, Some(file)) {
        Ok(collection) => Ok(collection.bugs.iter().map(|bug| bug.instance_hash()).collect()),
        Err(error) => Err(match error.uncaught(READER) {
            Stop::Uncaught(cause) if cause.class() == "org.dom4j.DocumentException" => {
                let message = format!("Error processing excludeBugs file: {file}");
                let class = "java.lang.IllegalArgumentException";
                let exception = JavaException::new(class, &message, &[&handler(589)]);
                Stop::Uncaught(exception.caused_by(cause.called_by(&[&handler(587)])))
            }
            Stop::Uncaught(exception) => Stop::Uncaught(exception.called_by(&[&handler(587)])),
            stop => stop,
        }),
    }
}
