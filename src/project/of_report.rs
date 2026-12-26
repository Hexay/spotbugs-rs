//! The project in a report, as `SAXBugCollectionHandler` adds it to that of a collection.

use std::path::Path;

use roxmltree::Node;

use super::{absolute_path, has_url_protocol, is_absolute_or_url, java_path, Project};
use crate::bugs::{parse_boolean, required, Malformed, Plugin};
use crate::filter::Filter;
use crate::java::unescape_xml;

impl Project {
    /// `setCurrentWorkingDirectory`, for the directory of a report.
    pub fn add_working_dir_of(&mut self, report: &str) {
        let Some(parent) = parent_of(report) else { return };
        let is_same = |known: &String| {
            if cfg!(windows) { known.eq_ignore_ascii_case(&parent) } else { *known == parent }
        };
        if !self.working_dirs.iter().any(is_same) {
            self.working_dirs.push(parent);
        }
    }

    /// `Project.add`
    pub fn add_all(&mut self, other: &Self) {
        other.files.iter().for_each(|file| self.add_file(file));
        other.source_dirs.iter().for_each(|dir| self.add_source_dir(dir));
        other.aux_entries.iter().for_each(|entry| self.add_aux_entry(entry));
    }

    /// `addSourceDirs`: a relative one is looked for next to the reports.
    pub fn find_source_dir(&mut self, name: &str) {
        let is_relative = !has_url_protocol(name) && !Path::new(name).is_absolute();
        let dirs = self.working_dirs.iter().filter(|_| is_relative);
        let paths = dirs.map(|dir| java_path(&Path::new(dir).join(name)));
        let mut found: Vec<_> = paths.filter(|path| path.exists()).collect();
        if found.is_empty() {
            found.push(name.into());
        }
        found.iter().for_each(|path| self.add_source_dir(&path.display().to_string()));
    }

    /// Relative paths start at the report, or stay as they are if there is no file.
    pub fn read_of_report(&mut self, node: Node, report: Option<&str>) -> Result<(), Malformed> {
        if let Some(name) = node.attribute("projectName") {
            self.name = Some(name.to_owned());
        }
        for child in node.children().filter(Node::is_element) {
            let path = || {
                let text = unescape_xml(child.text().unwrap_or_default());
                report.map_or_else(|| text.clone(), |report| resolve(&text, report))
            };
            match child.tag_name().name() {
                "Jar" => self.add_file(&path()),
                "AuxClasspathEntry" => self.add_aux_entry(&path()),
                "SrcDir" => self.add_source_dir(&path()),
                "SuppressionFilter" | "FindBugsFilter" => {
                    let filter = Filter::from_element(child);
                    self.suppressions = Some(filter.map_err(|e| Malformed::Content(e.message()))?);
                }
                "Plugin" => {
                    let is_core = required(child, "id")? == Plugin::core().id;
                    let is_enabled = parse_boolean(&required(child, "enabled")?);
                    if is_core {
                        self.enables_core_plugin = Some(is_enabled);
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }
}

/// `File.getParent`
fn parent_of(file: &str) -> Option<String> {
    let path = java_path(Path::new(file));
    let parent = path.parent()?.display().to_string();
    (!parent.is_empty()).then_some(parent)
}

fn resolve(path: &str, report: &str) -> String {
    if is_absolute_or_url(path) {
        return path.to_owned();
    }
    let path = match parent_of(report) {
        Some(parent) => format!("{parent}/{path}"),
        None => path.to_owned(),
    };
    absolute_path(&path).unwrap_or(path)
}
