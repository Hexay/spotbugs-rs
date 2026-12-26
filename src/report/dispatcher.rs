//! Port of `BugReportDispatcher` and of what the reporters do with a bug.

use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::HashMap;
use std::io;
use std::rc::Rc;

use super::html::{self, load_stylesheet, to_html};
use super::html_failure::Failure;
use super::sarif::to_sarif;
use super::text::{emacs_line, text_line, text_line_start};
use super::xdocs::XDocs;
use super::{EXECUTE_CALLERS, MAIN_CALLERS};
use super::{ErrorLog, ProjectStats, Report, RunInfo, Sink, XmlMode};
use crate::bugs::{BugCollection, BugInstance};
use crate::java::JavaException;
use crate::project::SourceFinder;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Format {
    /// `PrintingBugReporter`: in the order of discovery.
    Text,
    /// `SortingBugReporter`
    SortedText,
    Emacs,
    Xml(XmlMode),
    XDocs,
    Sarif,
    /// With the name of a stylesheet.
    Html(String),
}

pub struct ReportRequest {
    pub format: Format,
    /// Without one of its own, a report goes to the shared sink.
    pub sink: Option<Sink>,
    /// Index of the project that was the last when the report was asked for.
    pub project: usize,
}

impl Format {
    /// Only such a reporter as the first one learns the names of the project and the release.
    pub fn has_collection(&self) -> bool {
        !matches!(self, Self::Text | Self::Emacs)
    }
}

pub struct Dispatcher {
    requests: Vec<ReportRequest>,
    shared: Sink,
    long_bug_codes: bool,
    /// Bugs of the reports that print at once, by type and priority. These compare bugs with
    /// `equals`, not in the report order.
    printed: HashMap<(&'static str, i32), Vec<BugInstance>>,
    sorted: Rc<RefCell<BugCollection>>,
    xdocs: XDocs,
    /// The dotted name of a class that no report can describe, and what happens if one tries.
    pub unreadable: Option<(String, JavaException)>,
    /// What stopped the last bug from being reported.
    pub escaped: Option<JavaException>,
}

/// How the reports ended.
pub struct Outcome {
    pub has_bugs: bool,
    /// Prevents all that would have followed.
    pub escaped: Option<JavaException>,
}

impl Dispatcher {
    pub fn new(requests: Vec<ReportRequest>, shared: Sink, long_bug_codes: bool) -> Self {
        Self {
            requests,
            shared,
            long_bug_codes,
            printed: HashMap::new(),
            sorted: Rc::default(),
            xdocs: XDocs::default(),
            unreadable: None,
            escaped: None,
        }
    }

    /// Grows with every report. `None` if the first reporter has no collection.
    pub fn collection(&self) -> Option<Rc<RefCell<BugCollection>>> {
        let first = self.requests.first()?;
        first.format.has_collection().then(|| Rc::clone(&self.sorted))
    }

    pub fn report(&mut self, bug: BugInstance, sources: &SourceFinder) -> io::Result<()> {
        if self.sorted.borrow_mut().add(bug.clone()) {
            self.xdocs.add(&bug);
        }
        let bug = bug.as_found();
        let printed = self.printed.entry((&bug.pattern.kind, bug.priority)).or_default();
        if printed.iter().any(|other| other.is_equal(&bug)) {
            return Ok(());
        }
        let class = bug.primary_class().map(|class| &class.class_name);
        let unreadable = self.unreadable.as_ref().filter(|(name, _)| Some(name) == class);
        for request in &mut self.requests {
            let line = match request.format {
                Format::Text if unreadable.is_some() => text_line_start(&bug, self.long_bug_codes),
                Format::Text => text_line(&bug, self.long_bug_codes),
                Format::Emacs if unreadable.is_some() => String::new(),
                Format::Emacs => emacs_line(&bug, sources),
                _ => continue,
            };
            request.sink.as_mut().unwrap_or(&mut self.shared).write(&line)?;
            if let Some((_, exception)) = unreadable {
                self.escaped = Some(exception.clone());
                return Ok(());
            }
        }
        printed.push(bug);
        Ok(())
    }

    /// Writes the other reports and closes all.
    pub fn finish(
        mut self,
        run: &RunInfo,
        mut stats: ProjectStats,
        errors: &ErrorLog,
        is_quiet: bool,
    ) -> io::Result<Outcome> {
        let sorted = self.sorted.borrow();
        stats.add_bugs(&sorted);
        let mut stats_of_others = ProjectStats::default();
        stats_of_others.add_bugs(&sorted);
        let run_of_others = run.as_seen_by_others();
        let has_several = self.requests.len() > 1;
        // Also what goes wrong in a report itself.
        let mut messages = String::new();
        for (index, request) in self.requests.iter_mut().enumerate() {
            let sink = request.sink.as_mut().unwrap_or(&mut self.shared);
            // The original only tells the first reporter about the run and the classes.
            let (run, stats) = match index {
                0 => (run, &stats),
                _ => (&run_of_others, &stats_of_others),
            };
            let project = request.project;
            let xml = |mode| Report { run, bugs: &sorted, stats, errors, project, mode };
            if let Some((_, exception)) =
                self.unreadable.take().filter(|_| request.format.has_collection())
            {
                if let Format::Xml(mode) = request.format {
                    sink.write(before_bugs(&xml(mode).to_xml()))?;
                }
                sink.close()?;
                return Ok(Outcome { has_bugs: true, escaped: Some(exception) });
            }
            let mut errors = Cow::Borrowed(errors);
            match &request.format {
                Format::Text | Format::Emacs => {}
                Format::SortedText => {
                    for bug in sorted.iter() {
                        sink.write(&text_line(bug, self.long_bug_codes))?;
                    }
                }
                Format::Xml(mode) => sink.write(&xml(*mode).to_xml())?,
                Format::XDocs => sink.write(&self.xdocs.to_xml(&errors))?,
                Format::Sarif => {
                    sink.write(&to_sarif(&sorted,&errors, &run.sources[project]))?;
                }
                Format::Html(name) => {
                    let document = xml(XmlMode::WithMessages).to_document();
                    if let Some(mut e) = write_html(sink, name, &document)? {
                        if has_several {
                            e = e.called_by(&html::DISPATCHER_CALLERS);
                        }
                        let e = e.called_by(&html::FINISH_CALLERS).called_by(&EXECUTE_CALLERS);
                        let e = e.called_by(&MAIN_CALLERS);
                        errors.to_mut().log_exception(html::ERROR.to_owned(), e);
                    }
                }
            }
            sink.close()?;
            messages.push_str(&errors.to_text());
        }
        if !is_quiet {
            eprint!("{messages}");
        }
        Ok(Outcome { has_bugs: !sorted.is_empty(), escaped: None })
    }
}

/// Returns an exception that the original logs.
fn write_html(sink: &mut Sink, name: &str, document: &str) -> io::Result<Option<JavaException>> {
    let stylesheet = match load_stylesheet(name) {
        Ok(stylesheet) => stylesheet,
        Err(exception) => return Ok(Some(exception)),
    };
    match to_html(name, &stylesheet, document) {
        Ok(html) => sink.write(&html).map(|()| None),
        Err(Failure::Unsupported(error)) => Err(error),
        Err(Failure::Thrown { written, message, exception }) => {
            eprint!("{message}");
            sink.write(&written)?;
            Ok(Some(exception))
        }
    }
}

/// What is written before the bugs are looked at.
// TODO: what the other formats have written by then.
fn before_bugs(document: &str) -> &str {
    const PROJECT_END: &str = "</Project>\n";
    let end = document.find(PROJECT_END).map_or(document.len(), |at| at + PROJECT_END.len());
    &document[..end]
}
