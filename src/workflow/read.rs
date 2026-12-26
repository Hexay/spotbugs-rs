//! Port of `SortedBugCollection.readXML` and of `SAXBugCollectionHandler`, for whole reports.

use std::io::Read;

use chrono::DateTime;
use flate2::read::GzDecoder;
use roxmltree::{Document, Node};

use super::collection::{AppVersion, Collection, Features};
use super::read_error::{ReadError, Source};
use super::Run;
use crate::bugs::{parse_boolean, parse_number, read_bug, required, Malformed, DISCARDED};
use crate::filter::unreadable_report;
use crate::java::{unescape_xml, JavaException};
use crate::report::{AnalysisError, SUMMARY_DATE};

const ROOT: &str = "BugCollection";

type Result<T> = std::result::Result<T, Malformed>;

impl Collection {
    /// Reads a file, or else stdin.
    pub fn load(run: &Run, file: Option<&str>) -> std::result::Result<Self, ReadError> {
        match file {
            Some(file) => Self::read_file(run, file),
            None => Self::read_input(run),
        }
    }

    fn read_file(run: &Run, file: &str) -> std::result::Result<Self, ReadError> {
        let mut data =
            std::fs::read(file).map_err(|e| ReadError::exact(unreadable_report(file, &e)))?;
        if file.ends_with(".gz") {
            let mut unpacked = Vec::new();
            GzDecoder::new(&data[..]).read_to_end(&mut unpacked).map_err(ReadError::unpacking)?;
            data = unpacked;
        }
        let mut collection = Self::new(run);
        collection.project.add_working_dir_of(file);
        collection.read_text(&String::from_utf8_lossy(&data), Source::File(file))?;
        Ok(collection)
    }

    fn read_input(run: &Run) -> std::result::Result<Self, ReadError> {
        const CHECKED: usize = 200;
        let mut data = Vec::new();
        std::io::stdin().read_to_end(&mut data).map_err(ReadError::unpacking)?;
        let text = String::from_utf8_lossy(&data);
        let start = String::from_utf8_lossy(&data[..data.len().min(CHECKED)]);
        if !start.split(['\n', '\r']).any(|line| line.starts_with("<BugCollection")) {
            return Err(ReadError::without_bugs());
        }
        let mut collection = Self::new(run);
        collection.read_text(&text, Source::Input)?;
        Ok(collection)
    }

    fn read_text(&mut self, text: &str, source: Source) -> std::result::Result<(), ReadError> {
        let document = Document::parse(text).map_err(|e| ReadError::syntax(text, &e, source))?;
        let root = document.root_element();
        if root.tag_name().name() != ROOT {
            return Err(ReadError::wrong_root(root.tag_name().name(), source));
        }
        self.read_root(root, source).map_err(|malformed| ReadError::malformed(malformed, source))
    }

    fn read_root(&mut self, root: Node, source: Source) -> Result<()> {
        let number = |name, default| {
            root.attribute(name).and_then(|text| text.parse().ok()).unwrap_or(default)
        };
        self.analysis_version = root.attribute("version").map(str::to_owned);
        self.sequence = number("sequence", 0);
        self.timestamp = number("timestamp", -1);
        if root.has_attribute("analysisTimestamp") {
            self.analysis_timestamp = number("analysisTimestamp", -1);
        }
        self.release = root.attribute("release").unwrap_or_default().to_owned();
        for node in elements(root) {
            match node.tag_name().name() {
                "Project" => self.project.read_of_report(node, source.file())?,
                "BugInstance" => {
                    let bug = read_bug(node)?;
                    if bug.primary_class().is_none() {
                        let message = "null class annotation: null,null".to_owned();
                        let class = "java.lang.IllegalStateException";
                        return Err(Malformed::Unchecked(class, message));
                    }
                    self.add_unchanged(bug);
                }
                "FindBugsSummary" => self.read_summary(node)?,
                "Errors" => self.read_errors(node),
                "ClassFeatures" => self.read_features(node)?,
                "History" => self.read_versions(node)?,
                _ => {}
            }
        }
        Ok(())
    }

    fn read_summary(&mut self, node: Node) -> Result<()> {
        let date = required(node, "timestamp")?;
        let stats = &mut self.stats;
        let totals = [
            ("total_classes", &mut stats.total_classes),
            ("total_size", &mut stats.total_size),
            ("referenced_classes", &mut stats.referenced_classes),
        ];
        for (name, total) in totals {
            if let Some(text) = node.attribute(name).filter(|text| !text.is_empty()) {
                *total = parse_number::<i32>(text)?.into();
            }
        }
        stats.vm_version = node.attribute("vm_version").map(str::to_owned);
        let parsed = DateTime::parse_from_str(&date, SUMMARY_DATE);
        stats.timestamp = parsed
            .map_err(|_| Malformed::Content(format!("Unparseable sequence number: '{date}'")))?
            .timestamp_millis();
        for package in children(node, "PackageStats") {
            let name = required(package, "package")?;
            let class_count = parse_number::<i32>(&required(package, "total_types")?)?;
            let size = parse_number::<i32>(&required(package, "total_size")?)?;
            stats.put_package(&name, class_count.into(), size.into());
            for class in children(package, "ClassStats") {
                let name = required(class, "class")?;
                let is_interface = parse_boolean(&required(class, "interface")?);
                let size = parse_number::<i32>(&required(class, "size")?)?;
                stats.add_class(&name, class.attribute("sourceFile"), is_interface, size.into());
            }
        }
        Ok(())
    }

    fn read_errors(&mut self, node: Node) {
        for child in elements(node) {
            match child.tag_name().name() {
                "MissingClass" => {
                    let name = content(child);
                    if !name.is_empty() && !name.starts_with('[') {
                        self.errors.missing_classes.push(name);
                    }
                }
                "AnalysisError" => {
                    self.errors.add(AnalysisError { message: content(child), exception: None });
                }
                "Error" => self.errors.add(read_error(child)),
                _ => {}
            }
        }
    }

    fn read_features(&mut self, node: Node) -> Result<()> {
        for set in children(node, "ClassFeatureSet") {
            let class = required(set, "class")?;
            let mut features = Features::new();
            for feature in children(set, "Feature") {
                features.insert(required(feature, "value")?, ());
            }
            self.features.insert(class, features);
        }
        Ok(())
    }

    fn read_versions(&mut self, node: Node) -> Result<()> {
        for child in children(node, "AppVersion") {
            let version = read_version(child).map_err(|malformed| match malformed {
                Malformed::Unchecked(..) => Malformed::Content("Invalid AppVersion element".to_owned()),
                content => content,
            })?;
            self.versions.push(version);
        }
        Ok(())
    }
}

fn read_version(node: Node) -> Result<AppVersion> {
    let mut version = AppVersion::new(parse_number(&required(node, "sequence")?)?);
    if let Some(timestamp) = node.attribute("timestamp") {
        version.timestamp = parse_number(timestamp)?;
    }
    if let Some(release) = node.attribute("release") {
        version.release = release.to_owned();
    }
    if let Some(size) = node.attribute("codeSize") {
        version.code_size = parse_number::<i32>(size)?.into();
    }
    if let Some(count) = node.attribute("numClasses") {
        version.class_count = parse_number::<i32>(count)?.into();
    }
    Ok(version)
}

fn read_error(node: Node) -> AnalysisError {
    let last = |tag| children(node, tag).last().map(content);
    let exception = last("Exception").map(|text| JavaException {
        text,
        frames: children(node, "StackTrace").map(content).collect(),
        ..JavaException::default()
    });
    let message = last("ErrorMessage").unwrap_or_else(|| "Unknown error".to_owned());
    AnalysisError { message, exception }
}

fn elements<'a, 'input: 'a>(node: Node<'a, 'input>) -> impl Iterator<Item = Node<'a, 'input>> {
    node.children().filter(|child| {
        child.is_element() && !DISCARDED.contains(&child.tag_name().name())
    })
}

fn children<'a, 'input: 'a>(
    node: Node<'a, 'input>,
    tag: &'static str,
) -> impl Iterator<Item = Node<'a, 'input>> {
    node.children().filter(move |child| child.has_tag_name(tag))
}

/// `getTextContents`
fn content(node: Node) -> String {
    unescape_xml(node.text().unwrap_or_default())
}
