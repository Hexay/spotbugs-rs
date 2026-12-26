//! Ports of `AnalysisError`, `ErrorCountingBugReporter` and `reportQueuedErrors`.

use std::collections::HashSet;

use super::XmlOutput;
use crate::java::{JavaException, LINE_END};

#[derive(Clone, PartialEq)]
pub struct AnalysisError {
    pub message: String,
    pub exception: Option<JavaException>,
}

/// What went wrong during the analysis.
#[derive(Default, Clone)]
pub struct ErrorLog {
    errors: Vec<AnalysisError>,
    counted: HashSet<String>,
    /// Dotted names in the order of discovery.
    pub missing_classes: Vec<String>,
}

impl ErrorLog {
    /// Only the first error with a message is kept.
    pub fn log(&mut self, message: String) {
        if self.counted.insert(message.clone()) {
            self.errors.push(AnalysisError { message, exception: None });
        }
    }

    /// Such errors do not count for the exit code, as in the original.
    pub fn log_exception(&mut self, message: String, exception: JavaException) {
        self.errors.push(AnalysisError { message, exception: Some(exception) });
    }

    /// `SortedBugCollection.addError`: without duplicates, and only as many as it wants.
    pub fn add(&mut self, error: AnalysisError) {
        const ENOUGH: usize = 1000;
        if self.errors.len() <= ENOUGH && !self.errors.contains(&error) {
            self.errors.push(error);
        }
    }

    /// `SortedBugCollection.addError` takes a `ClassNotFoundException` for a missing class.
    // TODO: note the class if the exception has a message.
    pub fn collected(&self) -> Self {
        let is_missing = |error: &AnalysisError| {
            let exception = error.exception.as_ref();
            exception.is_some_and(|e| e.text.starts_with("java.lang.ClassNotFoundException"))
        };
        let mut collected = self.clone();
        collected.errors.retain(|error| !is_missing(error));
        collected
    }

    pub fn clear(&mut self) {
        self.errors.clear();
    }

    pub fn affects_exit_code(&self) -> bool {
        !self.counted.is_empty()
    }

    /// Of the errors without an exception.
    pub fn plain_messages(&self) -> impl Iterator<Item = &str> {
        let errors = self.errors.iter().filter(|error| error.exception.is_none());
        errors.map(|error| error.message.as_str())
    }

    pub fn sorted_missing_classes(&self) -> Vec<&String> {
        let mut names: Vec<_> = self.missing_classes.iter().collect();
        names.sort();
        names.dedup();
        names
    }

    pub fn iter(&self) -> std::slice::Iter<'_, AnalysisError> {
        self.errors.iter()
    }

    /// The text for stderr. Each reporter prints its own copy.
    pub fn to_text(&self) -> String {
        let mut lines = Vec::new();
        if !self.errors.is_empty() {
            lines.push("The following errors occurred during analysis:".to_owned());
        }
        for error in &self.errors {
            lines.push(format!("  {}", error.message.replace('\t', "  ")));
            if let Some(exception) = &error.exception {
                lines.push(format!("    {}", exception.text.replace('\t', "  ")));
                lines.extend(exception.located_frames().iter().map(|frame| format!("      At {frame}")));
            }
        }
        if !self.missing_classes.is_empty() {
            lines.push("The following classes needed for analysis were missing:".to_owned());
        }
        lines.extend(self.missing_classes.iter().map(|name| format!("  {name}")));
        if !self.errors.is_empty() {
            lines.push(String::new());
        }
        lines.iter().map(|line| format!("{line}{LINE_END}")).collect()
    }

    pub fn write_xml(&self, xml: &mut XmlOutput) {
        let missing = self.sorted_missing_classes();
        // `BoundedLinkedHashSet`; the reporter that writes to stderr keeps them all.
        let mut errors: Vec<&AnalysisError> = Vec::new();
        for error in &self.errors {
            if errors.len() <= 1000 && !errors.contains(&error) {
                errors.push(error);
            }
        }
        xml.start_tag("Errors");
        xml.attribute("errors", errors.len());
        xml.attribute("missingClasses", missing.len());
        xml.stop_tag();
        for error in errors {
            xml.open_tag("Error");
            xml.text_element("ErrorMessage", &error.message);
            if let Some(exception) = &error.exception {
                xml.text_element("Exception", &exception.text);
                let frames = exception.located_frames();
                frames.iter().for_each(|frame| xml.text_element("StackTrace", frame));
            }
            xml.close_tag("Error");
        }
        missing.into_iter().for_each(|name| xml.text_element("MissingClass", name));
        xml.close_tag("Errors");
    }
}
