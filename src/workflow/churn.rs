//! Port of `workflow/Churn`: `churn`.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use super::collection::Collection;
use super::command_line::{parse_int, CommandLine, Given};
use super::Run;
use crate::bugs::{BugInstance, Catalog};
use crate::cli::options::{option, Form};
use crate::cli::Stop;
use crate::java::{JavaException, FRAMES_OF_WRITE, LINE_END};

const COMMAND_LINE: CommandLine = CommandLine {
    usage: "Usage: edu.umd.cs.findbugs.workflow.Churn [options] [<xml results> [<history>]] ",
    options: &[option(
        "-fixRate",
        Form::WithArgument("percentage"),
        "expected fix rate for chi test",
    )],
    unlisted: &[],
    files: 0..=2,
    callers: &["edu.umd.cs.findbugs.workflow.Churn.main(Churn.java:225)"],
};

const TOLERANCE: f64 = 0.05;

#[derive(Default)]
struct Data {
    persist: i32,
    fixed: i32,
    last_count: HashMap<i64, i32>,
}

impl Data {
    fn update(&mut self, bug: &BugInstance) {
        if bug.history.is_dead() {
            self.fixed += 1;
        } else {
            self.persist += 1;
        }
        // The original does not count the first one of a version.
        let count = self.last_count.entry(bug.history.last).or_insert(-1);
        *count += i32::from(bug.history.last != -1);
    }

    fn max_removed_at_once(&self) -> i32 {
        self.last_count.values().copied().max().unwrap_or(0).max(0)
    }

    fn chi(&self, low: f64, high: f64) -> f64 {
        let total = f64::from(self.persist + self.fixed);
        let rate = f64::from(self.fixed) / total;
        if low <= rate && rate <= high {
            return 0.0;
        }
        let base = if rate < low { low } else { high };
        let square = |value: i32, expected: f64| {
            (f64::from(value) - expected) * (f64::from(value) - expected) / expected
        };
        let chi = square(self.fixed, base * total) + square(self.persist, (1.0 - base) * total);
        if rate < low { -chi } else { chi }
    }
}

fn main_frame(line: u32) -> String {
    format!("edu.umd.cs.findbugs.workflow.Churn.main(Churn.java:{line})")
}

pub fn main(run: &Run, args: &[String]) -> Result<i32, Stop> {
    let mut fix_rate = -1;
    let files = COMMAND_LINE.parse(run, args, |given| {
        if let Given::Option(_, value) = given {
            let class = "edu.umd.cs.findbugs.workflow.Churn$ChurnCommandLine";
            let caller = format!("{class}.handleOptionWithArgument(Churn.java:212)");
            fix_rate = parse_int(value, &caller)?;
        }
        Ok(())
    })?;
    let line = if files.is_empty() { 231 } else { 229 };
    let collection = Collection::load(run, files.first().map(String::as_str))
        .map_err(|error| error.uncaught(&main_frame(line)))?;
    let mut data = BTreeMap::from([("all", Data::default())]);
    let decay = print_bugs(&collection, &mut data)?;
    if let Some(file) = files.get(1) {
        // The original opens the file but writes to the standard output.
        std::fs::File::create(file).map_err(|error| {
            let exception = JavaException::of_file(Path::new(file), &error, FRAMES_OF_WRITE);
            Stop::Uncaught(exception.called_by(&[&main_frame(238)]))
        })?;
    }
    print!("{decay}");
    print_rates(&data, fix_rate);
    Ok(0)
}

/// Returns the table of the decay.
fn print_bugs(
    collection: &Collection,
    data: &mut BTreeMap<&'static str, Data>,
) -> Result<String, Stop> {
    let impossible = || Stop::Unsupported("a bug has an impossible range of versions".to_owned());
    let length = usize::try_from(collection.sequence).map_err(|_| impossible())? + 1;
    let (mut alive, mut died) = (vec![0; length], vec![0; length]);
    for bug in collection.bugs.iter() {
        let key = match Catalog::get().category_abbreviation(&bug.pattern.category) {
            Some("C") => "C",
            Some("N") => "N",
            _ => "O",
        };
        data.entry(key).or_default().update(bug);
        data.entry("all").or_default().update(bug);
        let (first, last) = (bug.history.first, bug.history.last);
        if last != -1 {
            print!("{last:3} #fixed {key}{LINE_END}");
        }
        if first == 0 {
            continue;
        }
        let end = if last == -1 { collection.sequence } else { last };
        let lifespan = end - first + 1;
        let index = usize::try_from(lifespan).ok().filter(|&index| index < length);
        let index = index.ok_or_else(impossible)?;
        if last != -1 {
            print!("{lifespan:3} #age {key}{LINE_END}{first:3} {last:3} #spread {key}{LINE_END}");
            died[index] += 1;
        }
        alive[..index].iter_mut().skip(1).for_each(|count| *count += 1);
    }
    let lines = (1..length).filter(|&time| alive[time] != 0).map(|time| {
        let (died, alive): (i32, i32) = (died[time], alive[time]);
        format!("{:3}% {died:4} {alive:5} {time:3} #decay{LINE_END}", died * 100 / alive)
    });
    Ok(lines.collect())
}

fn print_rates(data: &BTreeMap<&'static str, Data>, fix_rate: i32) {
    let all = &data["all"];
    let rate = match fix_rate {
        -1 => f64::from(all.fixed) / f64::from(all.fixed + all.persist),
        percentage => f64::from(percentage) / 100.0,
    };
    print!("    chi   % const   fix   max  kind{LINE_END}");
    for (key, data) in data {
        let total = data.persist + data.fixed;
        if total >= 2 {
            print!(
                "{:7} {:3} {:5} {:5} {:5} {key}{LINE_END}",
                data.chi(rate - TOLERANCE, rate + TOLERANCE) as i32,
                data.fixed * 100 / total,
                data.persist,
                data.fixed,
                data.max_removed_at_once()
            );
        }
    }
}
