//! Port of `PrintingBugReporter.main`: `convertXmlToText`.

use std::collections::BTreeMap;
use std::path::Path;

use super::collection::Collection;
use super::command_line::{parse_int, CommandLine, Given};
use super::Run;
use crate::bugs::{Catalog, VISIBLE_RANK_MAX};
use crate::cli::options::{option, Form, PATH_LIST};
use crate::cli::Stop;
use crate::java::{file_uri, JavaException, FRAMES_OF_WRITE, LINE_END};
use crate::project::SourceFinder;
use crate::report::{
    load_stylesheet, text_line_with, to_html, HtmlFailure, Sink, DEFAULT_STYLESHEET,
};

use Form::{Switch, WithArgument, WithPart};

const COMMAND_LINE: CommandLine = CommandLine {
    usage: "Usage: edu.umd.cs.findbugs.PrintingBugReporter$PrintingCommandLine [options] [<xml results> [<test results>]] ",
    options: &[
        option("-longBugCodes", Switch, "use long bug codes when generating text"),
        option("-rank", Switch, "list rank when generating text"),
        option("-maxRank", WithArgument("max rank"), "only list bugs of this rank or less"),
        option("-summarizeMaxRank", WithArgument("max rank"), "summary bugs with of this rank or less"),
        option("-history", Switch, "report first and last versions for each bug"),
        option("-applySuppression", Switch, "exclude any bugs that match suppression filters"),
        option("-html", WithPart("stylesheet"), "Generate HTML output (default stylesheet is default.xsl)"),
        option("-pluginList", WithArgument(PATH_LIST), "specify list of plugin Jar files to load"),
        option("-exitcode", Switch, "set exit code of process"),
    ],
    unlisted: &[],
    files: 0..=2,
    callers: &["edu.umd.cs.findbugs.PrintingBugReporter.main(PrintingBugReporter.java:151)"],
};

struct Options {
    long_bug_codes: bool,
    shows_rank: bool,
    max_rank: i32,
    summarized_rank: i32,
    shows_history: bool,
    applies_suppressions: bool,
    stylesheet: Option<String>,
    sets_exit_code: bool,
}

impl Options {
    fn handle(&mut self, given: Given) -> Result<(), Stop> {
        let rank = |value, line| {
            let handler = "PrintingBugReporter$PrintingCommandLine.handleOptionWithArgument";
            let frame = format!("edu.umd.cs.findbugs.{handler}(PrintingBugReporter.java:{line})");
            parse_int(value, &frame)
        };
        match given {
            Given::Switch("-longBugCodes", _) => self.long_bug_codes = true,
            Given::Switch("-rank", _) => self.shows_rank = true,
            Given::Switch("-history", _) => self.shows_history = true,
            Given::Switch("-applySuppression", _) => self.applies_suppressions = true,
            Given::Switch("-html", part) => {
                let name = if part.is_empty() { DEFAULT_STYLESHEET.to_owned() } else { part };
                self.stylesheet = Some(name);
            }
            Given::Switch(..) => self.sets_exit_code = true,
            Given::Option("-maxRank", value) => self.max_rank = rank(value, 136)?,
            Given::Option("-summarizeMaxRank", value) => self.summarized_rank = rank(value, 138)?,
            // Files that do not exist are ignored.
            Given::Option(_, plugins) => {
                let separator = if cfg!(windows) { ';' } else { ':' };
                if plugins.split(separator).any(|file| Path::new(file).is_file()) {
                    return Err(Stop::Unsupported("plugins are not supported".to_owned()));
                }
            }
        }
        Ok(())
    }
}

pub fn main(run: &Run, args: &[String]) -> Result<i32, Stop> {
    let mut options = Options {
        long_bug_codes: false,
        shows_rank: false,
        max_rank: VISIBLE_RANK_MAX,
        summarized_rank: VISIBLE_RANK_MAX,
        shows_history: false,
        applies_suppressions: false,
        stylesheet: None,
        sets_exit_code: false,
    };
    let files = COMMAND_LINE.parse(run, args, |given| options.handle(given))?;
    let output = files.get(1).map(String::as_str);
    if let Some(stylesheet) = &options.stylesheet {
        print_html(run, stylesheet, options.applies_suppressions, files.first(), output)?;
        return Ok(0);
    }
    let line = if files.is_empty() { 166 } else { 164 };
    let collection = Collection::load(run, files.first().map(String::as_str))
        .map_err(|e| e.uncaught(&frame("main", line)))?;
    let mut sink = open(output, &frame("main", 170))?;
    let found = print_text(&options, &collection, &mut sink, output.is_some())?;
    if !options.sets_exit_code {
        return Ok(0);
    }
    let code = i32::from(found);
    let flag = if found { format!("Setting 'bugs found' flag (1){LINE_END}") } else { String::new() };
    eprint!("Calculating exit code...{LINE_END}{flag}Exit code set to: {code}{LINE_END}");
    Ok(code)
}

fn frame(method: &str, line: u32) -> String {
    format!("edu.umd.cs.findbugs.PrintingBugReporter.{method}(PrintingBugReporter.java:{line})")
}

fn open(file: Option<&str>, caller: &str) -> Result<Sink, Stop> {
    let Some(file) = file else { return Ok(Sink::Stdout) };
    let path = Path::new(file);
    Sink::create(path, false).map_err(|error| {
        let exception = JavaException::of_file(path, &error, FRAMES_OF_WRITE);
        Stop::Uncaught(exception.called_by(&[caller]))
    })
}

/// Returns whether there are bugs.
fn print_text(
    options: &Options,
    collection: &Collection,
    sink: &mut Sink,
    has_output: bool,
) -> Result<bool, Stop> {
    let (sources, _) = SourceFinder::new(&collection.project.source_dirs);
    let filter = collection.project.suppressions.as_ref().filter(|_| options.applies_suppressions);
    let mut text = String::new();
    let mut found = false;
    let mut summarized: BTreeMap<&str, usize> = BTreeMap::new();
    for bug in collection.bugs.iter() {
        if filter.is_some_and(|filter| filter.matches(bug, &sources)) {
            continue;
        }
        let rank = bug.rank();
        if rank <= options.max_rank {
            found = true;
            if options.shows_rank {
                text.push_str(&format!("{rank:2} "));
            }
            text.push_str(&text_line_with(bug, options.long_bug_codes, options.shows_history));
        } else if rank <= options.summarized_rank {
            found = true;
            *summarized.entry(&bug.pattern.category).or_default() += 1;
        }
    }
    let written = sink.write(&text).and_then(|()| sink.close());
    written.map_err(|error| Stop::Unsupported(error.to_string()))?;
    // Otherwise the original has closed stdout already.
    if has_output {
        for (category, count) in summarized {
            let description = Catalog::get().category_description(category).unwrap_or(category);
            print!("{count:4} low ranked {description} issues{LINE_END}");
        }
    }
    Ok(found)
}

/// `PrintingBugReporter.xslt`
fn print_html(
    run: &Run,
    stylesheet: &str,
    applies_suppressions: bool,
    input: Option<&String>,
    output: Option<&str>,
) -> Result<(), Stop> {
    let main = frame("main", 158);
    let below_main = |stop: Stop| stop.called_by(&[&main]);
    let line = if input.is_some() { 230 } else { 232 };
    let mut collection = Collection::load(run, input.map(String::as_str))
        .map_err(|e| below_main(e.uncaught(&frame("xslt", line))))?;
    collection.applies_suppressions = applies_suppressions;
    collection.has_messages = true;
    let mut sink = open(output, &frame("xslt", 235)).map_err(below_main)?;
    let failed = |error: std::io::Error| Stop::Unsupported(error.to_string());
    let text = load_stylesheet(stylesheet).map_err(|exception| {
        below_main(Stop::Uncaught(exception.called_by(&[&frame("xslt", 239)])))
    })?;
    let (html, outcome) = match to_html(stylesheet, &text, &collection.to_document(run)) {
        Ok(html) => (html, Ok(())),
        Err(HtmlFailure::Unsupported(error)) => return Err(failed(error)),
        Err(HtmlFailure::Thrown { written, message, exception }) => {
            eprint!("{message}");
            let exception = exception.called_by(&[&frame("xslt", 239)]).located(&place(stylesheet));
            (written, Err(below_main(Stop::Uncaught(exception))))
        }
    };
    sink.write(&html).and_then(|()| sink.close()).map_err(failed)?;
    outcome
}

/// `TransformerException.getLocationAsString` for the error in `color.xsl`.
fn place(stylesheet: &str) -> String {
    let uri = file_uri(stylesheet).replacen("file:/", "file:///", 1);
    format!("; SystemID: {uri}; Line#: 295; Column#: 5{LINE_END}")
}
