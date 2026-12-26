//! Port of `HTMLBugReporter`.

use std::path::Path;

use super::html_failure::Failure;
use crate::java::JavaException;
use crate::xslt::transform;

pub const DEFAULT_STYLESHEET: &str = "default.xsl";
const COLOR: &str = include_str!("../../resources/color.xsl");

/// Those that come with SpotBugs.
const BUNDLED: [(&str, &str); 6] = [
    (DEFAULT_STYLESHEET, include_str!("../../resources/default.xsl")),
    ("color.xsl", COLOR),
    ("fancy.xsl", include_str!("../../resources/fancy.xsl")),
    ("fancy-hist.xsl", include_str!("../../resources/fancy-hist.xsl")),
    ("plain.xsl", include_str!("../../resources/plain.xsl")),
    ("summary.xsl", include_str!("../../resources/summary.xsl")),
];

pub const ERROR: &str = "Could not generate HTML output";

/// Above `FINISH_CALLERS` if there are several reports.
pub const DISPATCHER_CALLERS: [&str; 10] = [
    "edu.umd.cs.findbugs.BugReportDispatcher.lambda$forEach$13(BugReportDispatcher.java:129)",
    "java.base/java.util.stream.ReferencePipeline$3$1.accept(ReferencePipeline.java:195)",
    "java.base/java.util.ArrayList$ArrayListSpliterator.forEachRemaining(ArrayList.java:1655)",
    "java.base/java.util.stream.AbstractPipeline.copyInto(AbstractPipeline.java:484)",
    "java.base/java.util.stream.AbstractPipeline.wrapAndCopyInto(AbstractPipeline.java:474)",
    "java.base/java.util.stream.ReduceOps$ReduceOp.evaluateSequential(ReduceOps.java:913)",
    "java.base/java.util.stream.AbstractPipeline.evaluate(AbstractPipeline.java:234)",
    "java.base/java.util.stream.ReferencePipeline.collect(ReferencePipeline.java:578)",
    "edu.umd.cs.findbugs.BugReportDispatcher.forEach(BugReportDispatcher.java:134)",
    "edu.umd.cs.findbugs.BugReportDispatcher.finish(BugReportDispatcher.java:49)",
];

pub const FINISH_CALLERS: [&str; 5] = [
    "edu.umd.cs.findbugs.DelegatingBugReporter.finish(DelegatingBugReporter.java:99)",
    "edu.umd.cs.findbugs.DelegatingBugReporter.finish(DelegatingBugReporter.java:99)",
    "edu.umd.cs.findbugs.SuppressionMatcherBugReporter.finish(SuppressionMatcherBugReporter.java:18)",
    "edu.umd.cs.findbugs.FindBugs2.analyzeApplication(FindBugs2.java:1166)",
    "edu.umd.cs.findbugs.FindBugs2.execute(FindBugs2.java:309)",
];

/// Whether `to_html` does what the original does for every report.
pub fn is_reliable(name: &str) -> bool {
    BUNDLED.iter().any(|(bundled, _)| *bundled == name) && !Path::new(name).exists()
}

/// A file, or else one of the bundled stylesheets. The exception has the frames down to `finish`.
pub fn load_stylesheet(name: &str) -> Result<String, JavaException> {
    let file = name.strip_prefix("file:").unwrap_or(name);
    if let Ok(text) = std::fs::read(file) {
        return Ok(String::from_utf8_lossy(&text).trim_start_matches('\u{FEFF}').to_owned());
    }
    let bundled = BUNDLED.iter().find(|(bundled, _)| *bundled == name);
    bundled.map(|(_, text)| (*text).to_owned()).ok_or_else(|| {
        let message = format!("Could not load HTML generation stylesheet {name}");
        let frames = [
            "edu.umd.cs.findbugs.HTMLBugReporter.getStylesheetStream(HTMLBugReporter.java:112)",
            "edu.umd.cs.findbugs.HTMLBugReporter.finish(HTMLBugReporter.java:65)",
        ];
        JavaException::new("java.io.IOException", &message, &frames)
    })
}

/// Transforms a report with messages.
pub fn to_html(name: &str, stylesheet: &str, report: &str) -> Result<String, Failure> {
    transform(stylesheet, report)
        .map_err(|failure| Failure::new(name, stylesheet == COLOR, failure))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_stylesheets_work_without_bugs() {
        for (name, stylesheet) in BUNDLED {
            let html = to_html(name, stylesheet, "<BugCollection/>").ok().unwrap();
            assert!(html.contains("<html"), "{name}");
        }
    }
}
