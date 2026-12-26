//! Port of `handleOptionWithArgument`.

use std::path::Path;

use super::preferences::parse_int;
use super::stop::{Result, ARGUMENT_CALLERS};
use super::switches::unsupported;
use super::{Preferences, Settings, Stop};
use crate::bugs::Plugin;
use crate::java::{no_first_character, JavaException, FRAMES_OF_READ};
use crate::project::{absolute_path, Project, ProjectError};
use crate::report::PriorityAdjuster;

const PATH_SEPARATOR: char = if cfg!(windows) { ';' } else { ':' };
const COMMAND_LINE: &str = "edu.umd.cs.findbugs.TextUICommandLine";

impl Settings {
    /// None is enabled by default, so that names after `-` have no effect.
    fn enable_decorators(&mut self, names: &str) -> Result<()> {
        for name in split(names, ',') {
            if name.is_empty() {
                let callers = [frame("handleOptionWithArgument", 480)];
                return Err(uncaught(no_first_character(), &callers));
            }
            if !name.starts_with('-') {
                self.decorators.enable(name.strip_prefix('+').unwrap_or(name));
            }
        }
        Ok(())
    }

    pub(super) fn argument(&mut self, name: &'static str, value: &str) -> Result<()> {
        self.remember(name, value);
        match name {
            "-output" | "-outputFile" => self.set_output(value)?,
            "-bugReporters" => self.enable_decorators(value)?,
            "-maxRank" => self.max_rank = parse_int(value).map_err(Stop::rejected)?,
            "-projectName" => value.clone_into(&mut self.project_name),
            "-release" => value.clone_into(&mut self.release_name),
            "-redoAnalysis" => self.redo_file = Some(value.to_owned()),
            "-sourceInfo" => self.source_info_file = Some(value.to_owned()),
            "-visitors" | "-omitVisitors" => {
                let is_enabled = name == "-visitors";
                if is_enabled {
                    self.preferences.enable_only();
                }
                for detector in tokens(value, ',').map(str::trim) {
                    self.enable(detector, is_enabled)?;
                }
            }
            "-chooseVisitors" => {
                for (is_enabled, detector) in choices(value, "Detector choices") {
                    self.enable(detector?, is_enabled)?;
                }
            }
            "-choosePlugins" => {
                for (is_enabled, plugin) in choices(value, "Plugin choices") {
                    choose_plugin(plugin?, is_enabled)?;
                }
            }
            "-adjustPriority" => {
                self.adjuster = PriorityAdjuster::parse(value).map_err(Stop::rejected)?;
            }
            "-bugCategories" => {
                self.categories = Some(tokens(value, ',').map(str::to_owned).collect());
            }
            "-onlyAnalyze" => {
                for item in tokens(value, ',') {
                    self.screener.add(item).map_err(Stop::Unsupported)?;
                }
            }
            "-exclude" => {
                self.preferences.exclude_files.insert(value.to_owned(), true);
            }
            "-excludeBugs" => {
                self.preferences.baseline_files.insert(value.to_owned(), true);
            }
            "-include" => {
                self.preferences.include_files.insert(value.to_owned(), true);
            }
            "-auxclasspathFromFile" => {
                for line in lines_of(value, "handleAuxClassPathFromFile", 782, 571)? {
                    self.project().add_aux_entry(&line);
                }
            }
            "-analyzeFromFile" => {
                for line in lines_of(value, "handleAnalyzeFromFile", 800, 573)? {
                    self.project().add_file(&line);
                }
            }
            "-auxclasspath" => {
                path_entries(value).for_each(|entry| self.project().add_aux_entry(entry));
            }
            "-sourcepath" => {
                for entry in path_entries(value) {
                    let path = absolute_path(entry).unwrap_or_else(|_| entry.to_owned());
                    self.project().add_source_dir(&path);
                }
            }
            "-userPrefs" => {
                let data = std::fs::read(value).map_err(|e| {
                    let exception = JavaException::of_file(Path::new(value), &e, FRAMES_OF_READ);
                    uncaught(exception, &[frame("handleOptionWithArgument", 585)])
                })?;
                self.preferences = Preferences::read(&data).map_err(Stop::rejected)?;
            }
            "-project" => self.load_project(value)?,
            // Without the libraries of an installation, the port has no use for it.
            "-home" => {}
            "-pluginList" => {
                if path_entries(value).any(|entry| Path::new(entry).is_file()) {
                    let reason = "Java plugins cannot be loaded, because there is no Java in this port";
                    return Err(Stop::Unsupported(reason.to_owned()));
                }
            }
            "-reanalyze" => {
                let thrown = ["edu.umd.cs.findbugs.FindBugsCommandLine.handleOptionWithArgument(FindBugsCommandLine.java:157)"];
                let exception = JavaException::new("java.lang.IllegalStateException", "", &thrown);
                return Err(uncaught(exception, &[frame("handleOptionWithArgument", 588)]));
            }
            _ => return Err(unsupported(name)),
        }
        Ok(())
    }

    fn enable(&mut self, name: &str, is_enabled: bool) -> Result<()> {
        if Plugin::core().detector(name).is_none() {
            return Err(Stop::rejected(format!("Unknown detector: {name}")));
        }
        self.preferences.enable(name, is_enabled);
        Ok(())
    }

    fn load_project(&mut self, name: &str) -> Result<()> {
        const READ: &str = "edu.umd.cs.findbugs.Project.readXML(Project.java:";
        const PARSE_FAILED: &str = "edu.umd.cs.findbugs.Project.readProject(Project.java:650)";
        let load = [
            "edu.umd.cs.findbugs.Project.readProject(Project.java:648)".to_owned(),
            "edu.umd.cs.findbugs.FindBugsCommandLine.loadProject(FindBugsCommandLine.java:169)".to_owned(),
            "edu.umd.cs.findbugs.FindBugsCommandLine.handleOptionWithArgument(FindBugsCommandLine.java:155)".to_owned(),
            frame("handleOptionWithArgument", 588),
        ];
        let project = Project::read(name).map_err(|e| match e {
            ProjectError::WrongName => Stop::rejected(format!("Can't read project from {name}")),
            ProjectError::Unreadable(e) => {
                let exception = JavaException::of_file(Path::new(name), &e, FRAMES_OF_READ);
                uncaught(exception.called_by(&[&format!("{READ}585)")]), &load)
            }
            ProjectError::WithoutTag => {
                let thrown =
                    ["edu.umd.cs.findbugs.util.Util.getXMLType(Util.java:195)", &format!("{READ}586)")];
                let message = "Didn't find xml tag";
                uncaught(JavaException::new("java.io.IOException", message, &thrown), &load)
            }
            ProjectError::WrongContent(message) => {
                let thrown = format!("{READ}594)");
                uncaught(JavaException::new("java.io.IOException", &message, &[&thrown]), &load)
            }
            ProjectError::Invalid(message) => {
                // TODO: the exception of the XML parser, with its frames.
                let text = "Couldn't read saved FindBugs project";
                let exception = JavaException::new("java.io.IOException", text, &[PARSE_FAILED]);
                let cause = JavaException::new("org.xml.sax.SAXParseException", &message, &[]);
                uncaught(exception.caused_by(cause), &load[1..])
            }
        })?;
        self.projects.push(project);
        Ok(())
    }
}

fn frame(method: &str, line: u32) -> String {
    format!("{COMMAND_LINE}.{method}(TextUICommandLine.java:{line})")
}

/// Thrown by a method that `callers` call to handle an option with an argument.
fn uncaught(exception: JavaException, callers: &[String]) -> Stop {
    let callers: Vec<&str> = callers.iter().map(String::as_str).collect();
    Stop::Uncaught(exception.called_by(&callers).called_by(&ARGUMENT_CALLERS))
}

/// `String.split`
fn split(text: &str, delimiter: char) -> Vec<&str> {
    let mut parts: Vec<&str> = text.split(delimiter).collect();
    while parts.last() == Some(&"") && !text.is_empty() {
        parts.pop();
    }
    parts
}

/// `StringTokenizer`
fn tokens(text: &str, delimiter: char) -> impl Iterator<Item = &str> {
    text.split(delimiter).filter(|token| !token.is_empty())
}

pub(super) fn path_entries(text: &str) -> impl Iterator<Item = &str> {
    tokens(text, PATH_SEPARATOR)
}

/// Names after `+` or `-`. Choices before a wrong one still count, as an unknown one is found
/// first.
fn choices<'a>(
    text: &'a str,
    description: &'a str,
) -> impl Iterator<Item = (bool, Result<&'a str>)> {
    tokens(text, ',').map(str::trim).map(move |choice| {
        let name = choice.strip_prefix(['+', '-']).ok_or_else(|| {
            let message = format!("{description} must start with \"+\" or \"-\" (saw {choice})");
            Stop::rejected(message)
        });
        (choice.starts_with('+'), name)
    })
}

fn choose_plugin(id: &str, is_enabled: bool) -> Result<()> {
    if id != Plugin::core().id {
        return Err(Stop::rejected(format!("Unknown plugin: {id}")));
    }
    if !is_enabled {
        return Err(Stop::rejected("Can't disable core plugin".to_owned()));
    }
    Ok(())
}

/// `-name` asks for a decorator to stay disabled, which all are.
/// The lines of a file that `method` reads, with the lines of both calls in the original.
fn lines_of(file: &str, method: &str, open_line: u32, call_line: u32) -> Result<Vec<String>> {
    let data = std::fs::read(file).map_err(|e| {
        let exception = JavaException::of_file(Path::new(file), &e, FRAMES_OF_READ);
        let reader = "edu.umd.cs.findbugs.charsets.UTF8.fileReader(UTF8.java:87)".to_owned();
        let callers =
            [reader, frame(method, open_line), frame("handleOptionWithArgument", call_line)];
        uncaught(exception, &callers)
    })?;
    Ok(String::from_utf8_lossy(&data).lines().map(str::to_owned).collect())
}
