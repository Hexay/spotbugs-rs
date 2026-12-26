//! Port of `workflow/MineBugHistory`: `mineBugHistory`.

use std::path::Path;

use chrono::DateTime;

use super::collection::{AppVersion, Collection};
use super::command_line::{CommandLine, Given};
use super::Run;
use crate::bugs::History;
use crate::cli::options::{option, Form};
use crate::cli::Stop;
use crate::java::{local_zone, JavaException,FRAMES_OF_WRITE, LINE_END};
use crate::report::Sink;

const COMMAND_LINE: CommandLine = CommandLine {
    usage: "Usage: edu.umd.cs.findbugs.workflow.MineBugHistory [options] [<xml results> [<history>]] ",
    options: &[
        option("-formatDates", Form::Switch, "render dates in textual form"),
        option("-noTabs", Form::Switch, "delimit columns with groups of spaces for better alignment"),
        option("-xml", Form::Switch, "output in XML format"),
        option("-summary", Form::Switch, "just summarize changes over the last ten entries"),
    ],
    unlisted: &[],
    files: 0..=2,
    callers: &["edu.umd.cs.findbugs.workflow.MineBugHistory.main(MineBugHistory.java:460)"],
};

const WIDTH: usize = 12;

const ADDED: usize = 0;
const NEW_CODE: usize = 1;
const REMOVED: usize = 2;
const REMOVED_CODE: usize = 3;
const RETAINED: usize = 4;
const DEAD: usize = 5;
const ACTIVE_NOW: usize = 6;
const COLUMNS: [&str; 7] = ["added", "newCode", "fixed", "removed", "retained", "dead", "active"];

struct Row {
    version: Option<AppVersion>,
    counts: [usize; COLUMNS.len()],
}

fn main_frame(line: u32) -> String {
    format!("edu.umd.cs.findbugs.workflow.MineBugHistory.main(MineBugHistory.java:{line})")
}

pub fn main(run: &Run, args: &[String]) -> Result<i32, Stop> {
    let mut has_dates = false;
    let mut format = "";
    let files = COMMAND_LINE.parse(run, args, |given| {
        match given {
            Given::Switch("-formatDates", _) => has_dates = true,
            Given::Switch(name, _) | Given::Option(name, _) => format = name,
        }
        Ok(())
    })?;
    let line = if files.is_empty() { 467 } else { 465 };
    let collection = Collection::load(run, files.first().map(String::as_str))
        .map_err(|error| error.uncaught(&main_frame(line)))?;
    let rows = rows_of(&collection);
    let text = match format {
        "-xml" => xml(&rows, has_dates)?,
        "-noTabs" => aligned(&rows, has_dates),
        "-summary" => summary(&rows, collection.errors.iter().len()),
        _ => with_tabs(&rows, has_dates),
    };
    let mut sink = match files.get(1) {
        None => Sink::Stdout,
        Some(file) => Sink::create(Path::new(file), false).map_err(|error| {
            let exception = JavaException::of_file(Path::new(file), &error, FRAMES_OF_WRITE);
            Stop::Uncaught(exception.called_by(&[&main_frame(476)]))
        })?,
    };
    let written = sink.write(&text).and_then(|()| sink.close());
    written.map_err(|error| Stop::Unsupported(error.to_string()))?;
    Ok(0)
}

fn rows_of(collection: &Collection) -> Vec<Row> {
    let versions = 0..=collection.sequence;
    versions
        .map(|sequence| {
            let mut counts = [0; COLUMNS.len()];
            for bug in collection.bugs.iter().filter(|bug| bug.history.first <= sequence) {
                let column = column_of(&bug.history, sequence);
                counts[column] += 1;
                counts[ACTIVE_NOW] += usize::from(matches!(column, ADDED | NEW_CODE | RETAINED));
            }
            let version = if sequence == collection.sequence {
                Some(collection.current_version())
            } else {
                collection.versions.iter().rfind(|version| version.sequence == sequence).cloned()
            };
            Row { version, counts }
        })
        .collect()
}

fn column_of(history: &History, now: i64) -> usize {
    let is_active_at = |time| !history.is_dead() || history.last >= time;
    match (history.first < now && is_active_at(now - 1), is_active_at(now)) {
        (true, true) => RETAINED,
        (true, false) if history.is_removed_by_change => REMOVED,
        (true, false) => REMOVED_CODE,
        (false, true) if history.is_introduced_by_change => ADDED,
        (false, true) => NEW_CODE,
        (false, false) => DEAD,
    }
}

impl Row {
    fn release(&self) -> &str {
        self.version.as_ref().map_or("", |version| &version.release)
    }

    fn time(&self) -> Option<i64> {
        self.version.as_ref().map(AppVersion::known_timestamp)
    }

    fn sizes(&self) -> [i64; 2] {
        self.version.as_ref().map_or([0; 2], |version| [version.class_count, version.code_size])
    }
}

fn day_of(time: i64) -> String {
    let date = DateTime::from_timestamp_millis(time).unwrap_or_default();
    date.with_timezone(&local_zone()).format("%Y.%m.%d").to_string()
}

fn with_tabs(rows: &[Row], has_dates: bool) -> String {
    let mut out =
        format!("seq\tversion\ttime\tclasses\tNCSS\t{}{LINE_END}", COLUMNS.join("\t"));
    for (sequence, row) in rows.iter().enumerate() {
        let time = match (has_dates, row.time()) {
            (true, time) => format!("\"{}\"", time.map(day_of).unwrap_or_default()),
            (false, time) => (time.unwrap_or(0) / 1000).to_string(),
        };
        let [classes, size] = row.sizes();
        // The original has a tab too many without a version.
        let extra = if row.version.is_none() { "\t" } else { "" };
        out += &format!("{sequence}\t{}\t{time}\t{extra}{classes}\t{size}", row.release());
        row.counts.iter().for_each(|count| out += &format!("\t{count}"));
        out += LINE_END;
    }
    out
}

fn aligned(rows: &[Row], has_dates: bool) -> String {
    let time_width = if has_dates { 12 } else { 10 };
    let columns: String = COLUMNS.iter().map(|name| format!(" {name:>WIDTH$}")).collect();
    let mut out = format!(
        "seq {:<19} {:<time_width$} classes {:>WIDTH$}{columns}{LINE_END}",
        "version", "time", "NCSS"
    );
    for (sequence, row) in rows.iter().enumerate() {
        let time = row.time().unwrap_or(0);
        let time = if has_dates { day_of(time) } else { (time / 1000).to_string() };
        let [classes, size] = row.sizes();
        let release = row.release();
        out += &format!(
            "{sequence:>3} {release:<19} {time:<time_width$} {classes:>7} {size:>WIDTH$}"
        );
        row.counts.iter().for_each(|count| out += &format!(" {count:>WIDTH$}"));
        out += LINE_END;
    }
    out
}

fn summary(rows: &[Row], errors: usize) -> String {
    const SHOWN: usize = 10;
    let mut out = String::new();
    for Row { counts, .. } in &rows[rows.len().saturating_sub(SHOWN)..] {
        let added = counts[ADDED] + counts[NEW_CODE];
        let removed = counts[REMOVED] + counts[REMOVED_CODE];
        out.push(' ');
        if added > 0 {
            out += &format!("+{added}");
        }
        if removed > 0 {
            out += &format!("-{removed}");
        }
        if added == 0 && removed == 0 {
            out.push('0');
        }
        out += &" ".repeat(WIDTH - out.len() % WIDTH);
    }
    if errors > 0 {
        out += &format!("     {errors} errors");
    }
    out + LINE_END
}

/// The names of the releases are not escaped.
fn xml(rows: &[Row], has_dates: bool) -> Result<String, Stop> {
    let mut out = format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>{LINE_END}<history>{LINE_END}");
    for (sequence, row) in rows.iter().enumerate() {
        let time = match &row.version {
            Some(version) if has_dates => version.date()?,
            None if has_dates => String::new(),
            _ => row.time().unwrap_or(0).to_string(),
        };
        let release = row.release();
        out += &format!("  <historyItem seq=\"{sequence}\" version=\"{release}\" time=\"{time}\">{LINE_END}");
        // Both are part of the active ones.
        let shown = [ADDED, REMOVED, REMOVED_CODE, DEAD, ACTIVE_NOW];
        for column in shown {
            let (name, count) = (COLUMNS[column], row.counts[column]);
            out += &format!("    <data  name=\"{name}\" value=\"{count}\"/>{LINE_END}");
        }
        out += &format!("  </historyItem>{LINE_END}");
    }
    Ok(out + "</history>")
}
