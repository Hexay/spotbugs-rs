//! Port of `SortedBugCollection.writeXML`.

use std::path::Path;

use super::collection::Collection;
use super::Run;
use crate::cli::Stop;
use crate::java::{JavaException, FRAMES_OF_WRITE};
use crate::project::SourceFinder;
use crate::report::{
    write_bugs, write_descriptions, write_project, RelativeSources, Sink, XmlOutput,
};

impl Collection {
    pub fn to_xml(&self, run: &Run) -> String {
        self.write(run, false)
    }

    /// `toDocument`
    pub fn to_document(&self, run: &Run) -> String {
        self.write(run, true)
    }

    fn write(&self, run: &Run, is_parsed_again: bool) -> String {
        let (sources, _) = SourceFinder::new(&self.project.source_dirs);
        let relative = RelativeSources::new(&self.project.source_dirs, &sources);
        let suppressions = self.project.suppressions.as_ref().filter(|_| self.applies_suppressions);
        let mut xml = XmlOutput::begin_document();
        xml.is_parsed_again = is_parsed_again;
        xml.relative_sources = relative.as_ref().filter(|_| self.has_messages);
        xml.start_tag("BugCollection");
        xml.attribute("version", self.analysis_version.as_deref().unwrap_or("null"));
        xml.attribute("sequence", self.sequence);
        xml.attribute("timestamp", self.timestamp);
        xml.attribute("analysisTimestamp", self.analysis_timestamp);
        xml.attribute("release", &self.release);
        xml.stop_tag();
        write_project(&mut xml, &self.project);
        write_bugs(&mut xml, &self.bugs, self.has_messages, |bug| {
            suppressions.is_some_and(|filter| filter.matches(bug, &sources))
        });
        if self.has_messages {
            write_descriptions(&mut xml, &self.bugs);
        }
        self.errors.write_xml(&mut xml);
        let bugs = self.has_messages.then_some(&self.bugs);
        self.stats.write_xml(&mut xml, &run.java.version, run.started, bugs);
        self.write_features(&mut xml);
        self.write_versions(&mut xml);
        xml.close_tag("BugCollection");
        xml.finish()
    }

    fn write_features(&self, xml: &mut XmlOutput) {
        xml.open_tag("ClassFeatures");
        for (class, features) in &self.features {
            xml.start_tag("ClassFeatureSet");
            xml.attribute("class", class);
            xml.stop_tag();
            for feature in features.keys() {
                xml.start_tag("Feature");
                xml.attribute("value", feature);
                xml.stop_empty_tag();
            }
            xml.close_tag("ClassFeatureSet");
        }
        xml.close_tag("ClassFeatures");
    }

    fn write_versions(&self, xml: &mut XmlOutput) {
        xml.open_tag("History");
        for version in &self.versions {
            xml.start_tag("AppVersion");
            xml.attribute("sequence", version.sequence);
            xml.attribute("timestamp", version.timestamp);
            xml.attribute("release", &version.release);
            xml.attribute("codeSize", version.code_size);
            xml.attribute("numClasses", version.class_count);
            xml.stop_empty_tag();
        }
        xml.close_tag("History");
    }

    /// To a file, compressed if its name ends in `.gz`, or else to stdout. `caller` is the frame
    /// of the program.
    pub fn save(&self, run: &Run, file: Option<&str>, caller: &str) -> Result<(), Stop> {
        const WRITE_XML: &str =
            "edu.umd.cs.findbugs.SortedBugCollection.writeXML(SortedBugCollection.java:404)";
        let mut sink = match file {
            None => Sink::Stdout,
            Some(file) => Sink::create(Path::new(file), file.ends_with(".gz")).map_err(|error| {
                let exception = JavaException::of_file(Path::new(file), &error, FRAMES_OF_WRITE);
                Stop::Uncaught(exception.called_by(&[WRITE_XML, caller]))
            })?,
        };
        let written = sink.write(&self.to_xml(run)).and_then(|()| sink.close());
        written.map_err(|error| Stop::Unsupported(error.to_string()))
    }
}
