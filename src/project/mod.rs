//! Port of `Project`: what to analyze, and with which class path and sources.

mod of_report;
mod source_finder;

use std::io::Error;
use std::path::{Path, PathBuf};

use chrono::NaiveDate;
use roxmltree::Node;

use crate::filter::Filter;
use crate::java::{local_millis, parse_xml, unescape_xml};

pub use crate::java::{absolute_path, java_path};
pub use source_finder::{canonical_path, guessed_path, SourceFinder};

/// `FindBugs.knownURLProtocolSet`
const URL_PROTOCOLS: [&str; 4] = ["file", "http", "https", "jar"];

#[derive(Default, Clone)]
pub struct Project {
    pub name: Option<String>,
    pub files: Vec<String>,
    pub aux_entries: Vec<String>,
    pub source_dirs: Vec<String>,
    /// Only the workflow commands have some: where the reports were that they read.
    pub working_dirs: Vec<String>,
    /// `None` if a report says nothing about it. No other plugin is known.
    pub enables_core_plugin: Option<bool>,
    /// Newest class or archive in epoch milliseconds, or the time set by `-timestampNow`.
    pub timestamp: Option<i64>,
    /// Matches the bugs that `-applySuppression` hides.
    pub suppressions: Option<Filter>,
}

/// Why a project file cannot be read.
#[derive(Debug)]
pub enum ProjectError {
    /// A name that ends neither in `.xml` nor in `.fbp`.
    WrongName,
    /// Cannot be opened.
    Unreadable(Error),
    WithoutTag,
    /// The `IOException` that the original throws itself.
    WrongContent(String),
    /// Not well-formed or with a broken filter.
    Invalid(String),
}

impl Project {
    pub fn add_file(&mut self, name: &str) {
        add_new(&mut self.files, name);
    }

    pub fn add_aux_entry(&mut self, name: &str) {
        add_new(&mut self.aux_entries, name);
    }

    pub fn add_source_dir(&mut self, name: &str) {
        add_new(&mut self.source_dirs, name);
    }

    /// Keeps the newest one that is plausible.
    pub fn add_timestamp(&mut self, millis: i64) {
        if millis > minimum_timestamp() {
            self.timestamp = self.timestamp.max(Some(millis));
        }
    }

    /// Port of `readProject`. Reads projects and the project in an XML report.
    pub fn read(name: &str) -> std::result::Result<Self, ProjectError> {
        if !name.ends_with(".xml") && !name.ends_with(".fbp") {
            return Err(ProjectError::WrongName);
        }
        let data = std::fs::read(name).map_err(ProjectError::Unreadable)?;
        let text = String::from_utf8_lossy(&data);
        let root = first_tag(&text).ok_or(ProjectError::WithoutTag)?;
        if root != "Project" && root != "BugCollection" {
            let message = format!("Can't load a project from a {root} file");
            return Err(ProjectError::WrongContent(message));
        }
        let document = parse_xml(&text).map_err(ProjectError::Invalid)?;
        let mut project = Self::default();
        let node = document.root_element();
        let node = match root {
            "Project" => Some(node),
            _ => node.children().find(|child| child.has_tag_name("Project")),
        };
        if let Some(node) = node {
            let file = PathBuf::from(absolute_path(name).map_err(ProjectError::Unreadable)?);
            project.read_element(node, file.parent().unwrap_or(&file))?;
        }
        Ok(project)
    }

    fn read_element(&mut self, node: Node, base: &Path) -> std::result::Result<(), ProjectError> {
        self.name = node.attribute("projectName").map(str::to_owned);
        for child in node.children().filter(Node::is_element) {
            let path = || make_absolute(&unescape_xml(child.text().unwrap_or_default()), base);
            match child.tag_name().name() {
                "Jar" => self.add_file(&path()),
                "AuxClasspathEntry" => self.add_aux_entry(&path()),
                "SrcDir" => self.add_source_dir(&path()),
                "SuppressionFilter" | "FindBugsFilter" => {
                    let filter = Filter::from_element(child)
                        .map_err(|e| ProjectError::Invalid(e.message()))?;
                    self.suppressions = Some(filter);
                }
                _ => {}
            }
        }
        Ok(())
    }
}

/// `FindBugs.MINIMUM_TIMESTAMP`: 23 January 1996, local time.
fn minimum_timestamp() -> i64 {
    let date = NaiveDate::from_ymd_opt(1996, 1, 23).and_then(|d| d.and_hms_opt(0, 0, 0));
    date.and_then(local_millis).unwrap_or_default()
}

/// `Util.getXMLType`: the first line that starts with a tag tells the name.
fn first_tag(text: &str) -> Option<&str> {
    text.lines().find_map(|line| {
        let rest = line.trim_start().strip_prefix('<')?;
        let end = rest.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'));
        let name = &rest[..end.unwrap_or(rest.len())];
        (!name.is_empty()).then_some(name)
    })
}

/// A name with a protocol is no file name.
pub fn has_url_protocol(name: &str) -> bool {
    name.split_once(':').is_some_and(|(protocol, _)| URL_PROTOCOLS.contains(&protocol))
}

/// `SAXBugCollectionHandler.makeAbsolute`: `..` stays in the path.
fn make_absolute(path: &str, base: &Path) -> String {
    if is_absolute_or_url(path) {
        return path.to_owned();
    }
    java_path(&base.join(path)).display().to_string()
}

fn is_absolute_or_url(path: &str) -> bool {
    path.contains("://")
        || ["http:", "https:", "file:"].iter().any(|protocol| path.starts_with(protocol))
        || Path::new(path).is_absolute()
}

fn add_new(list: &mut Vec<String>, name: &str) {
    if !list.iter().any(|known| known == name) {
        list.push(name.to_owned());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_type_of_a_file() {
        assert_eq!(first_tag("<?xml version='1.0'?>\n\n  <Project a='b'>"), Some("Project"));
        assert_eq!(first_tag("text\n"), None);
    }

    #[test]
    fn knows_protocols() {
        assert!(has_url_protocol("file:/a.jar"));
        assert!(!has_url_protocol("C:/a.jar"));
    }
}
