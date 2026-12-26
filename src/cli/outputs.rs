//! Where reports go: `handleOutputFilePath`, `addDistinctBugReporter` and `-output`.

use std::path::{Path, PathBuf};

use super::preferences::normalize;
use super::stop::{Result, SWITCH_CALLERS};
use super::{Settings, Stop};
use crate::java::{JavaException, FRAMES_OF_WRITE, LINE_END};
use crate::project::java_path;
use crate::report::{Format, ReportRequest, Sink};

const OUTPUT_FRAME: &str =
    "edu.umd.cs.findbugs.TextUICommandLine.handleOutputFilePath(TextUICommandLine.java:";

impl Settings {
    /// The part is `format=file`, where both are optional. `line` is that of the call in the
    /// original.
    pub(super) fn add_report(
        &mut self,
        part: &str,
        line: u32,
        format: impl FnOnce(&str) -> Result<Format>,
    ) -> Result<()> {
        let project = self.projects.len() - 1;
        let Some((kind, file)) = part.split_once('=') else {
            let format = format(part)?;
            self.reports.push(ReportRequest { format, sink: None, project });
            return Ok(());
        };
        let path = normalize(Path::new(file));
        let path = std::path::absolute(&path).unwrap_or(path);
        let sink = Sink::create(&path, extension(&path) == "gz").map_err(|e| {
            let caller =
                format!("edu.umd.cs.findbugs.TextUICommandLine.handleOption(TextUICommandLine.java:{line})");
            let cause = JavaException::of_file(&path, &e, FRAMES_OF_WRITE)
                .called_by(&[&format!("{OUTPUT_FRAME}287)")]);
            let thrown = &[&*format!("{OUTPUT_FRAME}294)")];
            let exception =
                JavaException::new("java.io.UncheckedIOException", &cause.text, thrown);
            let exception = exception.caused_by(cause).called_by(&[&caller]);
            Stop::Uncaught(exception.called_by(&SWITCH_CALLERS))
        })?;
        let format = format(kind)?;
        if !self.report_files.contains(&path) {
            self.report_files.push(path);
            self.reports.push(ReportRequest { format, sink: Some(sink), project });
        }
        Ok(())
    }

    pub(super) fn set_output(&mut self, value: &str) -> Result<()> {
        let path = java_path(Path::new(value));
        if let Some((first, _)) = &self.output {
            let first = first.display();
            return Err(Stop::rejected(format!("output set twice; to {first} and to {value}")));
        }
        let sink = Sink::create(&path, value.ends_with(".gz")).map_err(|e| {
            let e = JavaException::of_file(&path, &e, &[]).text;
            Stop::Exit(1, format!("Couldn't open {} for output: {e}{LINE_END}", path.display()))
        })?;
        self.output = Some((path, sink));
        Ok(())
    }

    /// Such a file makes the original expect an XML report, but it does not add one.
    pub(super) fn names_xml_output(&self) -> bool {
        self.output.as_ref().is_some_and(|(path, _)| {
            let uncompressed = match extension(path).as_str() {
                "gz" => path.with_extension(""),
                _ => path.clone(),
            };
            matches!(extension(&uncompressed).as_str(), "xml" | "fba")
        })
    }
}

/// `Util.getFileExtension`
fn extension(path: &PathBuf) -> String {
    path.extension().map(|found| found.to_string_lossy().to_lowercase()).unwrap_or_default()
}
