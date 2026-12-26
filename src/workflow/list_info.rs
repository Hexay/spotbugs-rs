//! Ports of the programs that print a few facts about reports: `listBugDatabaseInfo`,
//! `printAppVersion`, `defectDensity` and `fb errors`.

use super::collection::{AppVersion, Collection};
use super::command_line::CommandLine;
use super::Run;
use crate::cli::options::{option, Form};
use crate::cli::Stop;
use crate::java::{double_to_string, LINE_END};

const LIST: CommandLine = CommandLine {
    usage: "Usage: edu.umd.cs.findbugs.workflow.ListBugDatabaseInfo [options] data1File data2File data3File ... ",
    options: &[option("-formatDates", Form::Switch, "render dates in textual form")],
    unlisted: &[],
    files: 0..=i32::MAX as usize,
    callers: &["edu.umd.cs.findbugs.workflow.ListBugDatabaseInfo.main(ListBugDatabaseInfo.java:76)"],
};

fn frame(class: &str, method: &str, line: u32) -> String {
    format!("edu.umd.cs.findbugs.workflow.{class}.{method}({class}.java:{line})")
}

/// `workflow/ListBugDatabaseInfo`
pub fn list(run: &Run, args: &[String]) -> Result<i32, Stop> {
    let mut has_dates = false;
    let files = LIST.parse(run, args, |_| {
        has_dates = true;
        Ok(())
    })?;
    let print_line = |file: Option<&str>, lines: [u32; 2]| {
        let [read, call] = lines.map(|line| {
            let method = if line < 90 { "main" } else { "listVersion" };
            frame("ListBugDatabaseInfo", method, line)
        });
        let collection = Collection::load(run, file)
            .map_err(|error| error.uncaught(&read).called_by(&[&call]))?;
        print!("{}{LINE_END}", describe(&collection, file, has_dates)?);
        Ok(())
    };
    if files.is_empty() {
        print_line(None, [97, 80])?;
        return Ok(0);
    }
    print!("version\ttime\tclasses\tNCSS\terrors\ttotal\thigh\tmedium\tlow\tfile{LINE_END}");
    files.iter().try_for_each(|file| print_line(Some(file), [99, 85]))?;
    Ok(0)
}

fn describe(collection: &Collection, file: Option<&str>, has_dates: bool) -> Result<String, Stop> {
    let AppVersion { release, class_count, code_size, .. } = collection.current_version();
    let version = collection.current_version();
    let time = if has_dates {
        format!("\"{}\"", version.date()?)
    } else {
        version.known_timestamp().to_string()
    };
    let bugs = *collection.stats.bugs.borrow();
    let [high, medium, low] = [1, 2, 3].map(|priority| bugs.of_priority(priority));
    let errors = collection.errors.iter().len();
    let total = bugs.total();
    let file = file.map(|file| format!("\t{file}")).unwrap_or_default();
    Ok(format!(
        "{release}\t{time}\t{class_count}\t{code_size}\t{errors}\t{total}\t{high}\t{medium}\t{low}{file}"
    ))
}

/// The report of a program that takes nothing else, or its usage.
fn only_report(run: &Run, args: &[String], class: &str, line: u32) -> Result<Collection, Stop> {
    let [file] = args else {
        print!("Usage: edu.umd.cs.findbugs.workflow.{class} <bug collection>{LINE_END}");
        return Err(Stop::Exit(1, String::new()));
    };
    Collection::load(run, Some(file)).map_err(|error| error.uncaught(&frame(class, "main", line)))
}

/// `workflow/PrintAppVersion`
pub fn print_version(run: &Run, args: &[String]) -> Result<i32, Stop> {
    let version = only_report(run, args, "PrintAppVersion", 38)?.current_version();
    // The number of classes is missing in the original.
    let AppVersion { sequence, release, code_size, .. } = &version;
    let time = version.known_timestamp();
    print!("{sequence},{time},{release},{code_size},{code_size}{LINE_END}");
    Ok(0)
}

/// `workflow/ListErrors`
pub fn list_errors(run: &Run, args: &[String]) -> Result<i32, Stop> {
    for error in only_report(run, args, "ListErrors", 39)?.errors.iter() {
        let exception = error.exception.as_ref().map(|exception| exception.text.as_str());
        let exception = exception.filter(|text| text.chars().any(|c| c > ' '));
        let exception = exception.map(|text| format!(" : {text}")).unwrap_or_default();
        print!("{}{exception}{LINE_END}", error.message);
    }
    Ok(0)
}

/// `workflow/DefectDensity`
pub fn density(run: &Run, args: &[String]) -> Result<i32, Stop> {
    const ENOUGH_BUGS: usize = 5;
    if args.len() > 1 || args.first().is_some_and(|arg| arg == "-help") {
        let usage = "Usage: edu.umd.cs.findbugs.workflow.DefectDensity [<infile>]";
        return Err(Stop::Exit(1, format!("{usage}{LINE_END}")));
    }
    let line = if args.is_empty() { 61 } else { 63 };
    let collection = Collection::load(run, args.first().map(String::as_str))
        .map_err(|error| error.uncaught(&frame("DefectDensity", "main", line)))?;
    let stats = &collection.stats;
    let bugs = stats.bugs.borrow().total();
    let of_project = density_of(bugs, stats.code_size());
    print!("kind\tname\tdensity/KNCSS\tbugs\tNCSS\t{LINE_END}");
    print_density("project", &collection.release, of_project, bugs, stats.code_size());
    for (name, package) in stats.packages.borrow().iter() {
        let package = package.borrow();
        let bugs = package.bugs.total();
        let of_package = density_of(bugs, package.size);
        if bugs < ENOUGH_BUGS || of_package.is_nan() || of_package < of_project {
            continue;
        }
        print_density("package", name, of_package, bugs, package.size);
        for (name, class) in &package.classes {
            let class = class.borrow();
            let bugs = class.bugs.total();
            let of_class = density_of(bugs, class.size);
            if bugs >= ENOUGH_BUGS && !of_class.is_nan() && of_class >= of_package {
                print_density("class", name, of_class, bugs, class.size);
            }
        }
    }
    Ok(0)
}

fn density_of(bugs: usize, size: i64) -> f64 {
    if size == 0 {
        return f64::NAN;
    }
    (10000.0 * bugs as f64 / size as f64 + 0.5).floor() / 10.0
}

fn print_density(kind: &str, name: &str, density: f64, bugs: usize, size: i64) {
    let density = double_to_string(density);
    print!("{kind}\t{name}\t{density}\t{bugs}\t{size}\t{LINE_END}");
}
