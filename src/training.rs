//! Port of `FindBugs.configureTrainingDatabases`: where to write databases, and those to read.

use std::path::Path;

use crate::analysis::{Problems, StoredTypes};
use crate::cli::Settings;
use crate::detect::training::{DEREFERENCED_FILE, NONNULL_RETURNS_FILE, STORED_TYPES_FILE};
use crate::detect::Shared;
use crate::java::{JavaException, FRAMES_OF_READ};
use crate::nullness::{read_dereferenced_parameters, read_nonnull_returns};
use crate::report::{EXECUTE_CALLERS, MAIN_CALLERS};

/// Databases that are read replace those about the JDK. A directory that does not exist ends the
/// program.
pub fn configure(options: &Settings, shared: &mut Shared) -> Result<(), JavaException> {
    if let Some(directory) = &options.training_output {
        shared.training_output = Some(existing(directory, "output", 219)?.to_owned());
    }
    if let Some(directory) = &options.training_input {
        let directory = existing(directory, "input", 229)?;
        let source = Source { directory, problems: &shared.classes.problems };
        let kind = "field store type database";
        shared.stored_types = source.load(STORED_TYPES_FILE, kind, 583, StoredTypes::read);
        let kind = "unconditional param deref database";
        let dereferenced =
            source.load(DEREFERENCED_FILE, kind, 584, read_dereferenced_parameters);
        *shared.nullness.dereferenced.borrow_mut() = dereferenced;
        let kind = "nonnull return db database";
        let nonnull = source.load(NONNULL_RETURNS_FILE, kind, 586, read_nonnull_returns);
        *shared.nullness.nonnull_returns.borrow_mut() = nonnull;
    }
    Ok(())
}

/// `line` is where the original throws.
fn existing<'a>(directory: &'a str, use_: &str, line: u32) -> Result<&'a Path, JavaException> {
    let path = Path::new(directory);
    if path.is_dir() {
        return Ok(path);
    }
    let message = format!("Training {use_} directory {directory} does not exist");
    let thrown =
        format!("edu.umd.cs.findbugs.FindBugs.configureTrainingDatabases(FindBugs.java:{line})");
    Err(JavaException::new("java.io.IOException", &message, &[&thrown]))
}

struct Source<'a> {
    directory: &'a Path,
    problems: &'a Problems,
}

impl Source<'_> {
    /// Without the file, the original goes on with an empty database. `line` is where it loads it.
    // TODO: log the error of an invalid line, and keep the lines before it.
    fn load<T: Default>(
        &self,
        file: &str,
        kind: &str,
        line: u32,
        read: impl Fn(&str) -> Option<T>,
    ) -> T {
        const CONTEXT: &str = "edu.umd.cs.findbugs.ba.AnalysisContext";
        let path = self.directory.join(file);
        let text = std::fs::read_to_string(&path).map_err(|e| {
            let callers = [
                "edu.umd.cs.findbugs.ba.interproc.PropertyDatabase.readFromFile(PropertyDatabase.java:127)",
                &format!("{CONTEXT}.loadPropertyDatabase(AnalysisContext.java:697)"),
                &format!("{CONTEXT}.loadInterproceduralDatabases(AnalysisContext.java:{line})"),
                "edu.umd.cs.findbugs.FindBugs.configureTrainingDatabases(FindBugs.java:232)",
                "edu.umd.cs.findbugs.FindBugs2.execute(FindBugs2.java:262)",
            ];
            let exception = JavaException::of_file(&path, &e, FRAMES_OF_READ).called_by(&callers);
            let exception = exception.called_by(&EXECUTE_CALLERS).called_by(&MAIN_CALLERS);
            self.problems.log_exception(format!("Error loading {kind}"), exception);
        });
        text.ok().and_then(|text| read(&text)).unwrap_or_default()
    }
}
