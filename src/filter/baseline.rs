//! Port of `ExcludingHashesBugReporter`: hashes of the bugs in an XML report.

use std::collections::HashSet;
use std::io::Error;
use std::path::{Path, PathBuf};

use crate::bugs::read_bug;
use crate::java::{parse_xml, JavaException, FRAMES_OF_READ};

const COLLECTION: &str = "BugCollection";

const READ_XML: &str = "edu.umd.cs.findbugs.SortedBugCollection.readXML(SortedBugCollection.java:260)";

/// The hashes are computed again, whatever `instanceHash` says.
pub fn read_baseline(file: &str) -> Result<HashSet<String>, JavaException> {
    const CALLERS: [&str; 2] = [
        "edu.umd.cs.findbugs.ExcludingHashesBugReporter.addToExcludedInstanceHashes(ExcludingHashesBugReporter.java:56)",
        "edu.umd.cs.findbugs.ExcludingHashesBugReporter.<init>(ExcludingHashesBugReporter.java:43)",
    ];
    const FAILED: &str = "edu.umd.cs.findbugs.SortedBugCollection.readXML(SortedBugCollection.java:279)";
    let data =
        std::fs::read(file).map_err(|e| unreadable_report(file, &e).called_by(&CALLERS))?;
    // The report only shows this exception, not the cause.
    parse(&String::from_utf8_lossy(&data)).map_err(|_| {
        let path: PathBuf = Path::new(file).components().collect();
        let message = format!("Failing reading {}", path.display());
        let exception =
            JavaException::new("org.dom4j.DocumentException", &message, &[FAILED, READ_XML]);
        exception.called_by(&CALLERS)
    })
}

/// With the frames down to `SortedBugCollection.readXML`.
pub fn unreadable_report(file: &str, error: &Error) -> JavaException {
    const OPEN_CALLERS: [&str; 3] = [
        "edu.umd.cs.findbugs.SortedBugCollection.progessMonitoredInputStream(SortedBugCollection.java:1245)",
        "edu.umd.cs.findbugs.SortedBugCollection.readXML(SortedBugCollection.java:273)",
        READ_XML,
    ];
    JavaException::of_file(Path::new(file), error, FRAMES_OF_READ).called_by(&OPEN_CALLERS)
}

fn parse(text: &str) -> Result<HashSet<String>, String> {
    let document = parse_xml(text)?;
    let root = document.root_element();
    let name = root.tag_name().name();
    if name != COLLECTION {
        return Err(format!("Invalid top-level element (expected {COLLECTION}, saw {name})"));
    }
    let bugs = root.children().filter(|node| node.has_tag_name("BugInstance"));
    let hashes = bugs.map(|node| read_bug(node).map(|bug| bug.instance_hash()));
    hashes.collect::<Result<_, _>>().map_err(|malformed| malformed.to_string())
}
