//! Port of `workflow/RejarClassesForAnalysis`: `rejarForAnalysis`.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use super::lines::{lines_of, read_lines};
use super::rejar_options::{frame_of, has_prefix, Options, COMMAND_LINE};
use super::Run;
use crate::classpath::{ClassEntry, Jar};
use crate::cli::Stop;
use crate::java::{character, date_to_string, LINE_END};
use crate::project::java_path;

pub(super) const MAIN: &str =
    "edu.umd.cs.findbugs.workflow.RejarClassesForAnalysis.main(RejarClassesForAnalysis.java:300)";

const LARGEST_CLASS: u64 = 1_000_000;

/// The first version that was found of a class, or the newest one.
pub(super) struct Copied {
    time: i64,
    pub file: String,
}

#[derive(Default)]
pub(super) struct Analysis {
    pub options: Options,
    pub copied: HashMap<String, Copied>,
    excluded: HashSet<String>,
    pub to_analyze: Vec<String>,
    pub out: String,
    pub err: String,
}

pub fn main(run: &Run, args: &[String]) -> Result<i32, Stop> {
    let mut options = Options::default();
    let files = COMMAND_LINE.parse(run, args, |given| options.set(given))?;
    let files = match &options.input_list {
        Some(list) => read_list(list, &frame_of(".execute", 328))?,
        None if files.is_empty() => lines_of(std::io::stdin())?,
        None => files.to_vec(),
    };
    let mut aux_files = match &options.aux_list {
        Some(list) => read_list(list, &frame_of(".execute", 336))?,
        None => Vec::new(),
    };
    aux_files.retain(|file| !files.contains(file));

    let mut analysis = Analysis { options, ..Analysis::default() };
    let jars = analysis.add_files(&files, false)?;
    let aux_jars = analysis.add_files(&aux_files, true)?;
    analysis.summarize(jars.len(), aux_jars.len());
    if !analysis.options.only_analyzes {
        if let Err(stop) = analysis.write_jars(&jars, &aux_jars) {
            eprint!("{}", analysis.err);
            print!("{}", analysis.out);
            return Err(stop);
        }
        analysis.out += &format!("All done{LINE_END}");
    }
    eprint!("{}", analysis.err);
    print!("{}", analysis.out);
    Ok(0)
}

fn read_list(file: &str, caller: &str) -> Result<Vec<String>, Stop> {
    read_lines(file, |exception| exception.called_by(&[caller, MAIN]))
}

impl Analysis {
    /// Returns the jars that have new classes.
    fn add_files(&mut self, files: &[String], is_aux: bool) -> Result<Vec<PathBuf>, Stop> {
        let mut used = Vec::new();
        for file in files {
            let path = java_path(Path::new(file));
            let modified = modified_millis(&path);
            if self.options.oldest.is_some_and(|oldest| modified < oldest) {
                let date = date_to_string(modified).ok_or_else(|| {
                    Stop::Unsupported(format!("the local time zone for the date of {file} is not known"))
                })?;
                self.err += &format!("Skipping {file}, too old ({date}){LINE_END}");
                continue;
            }
            let before = self.copied.len();
            let mut has_classes = false;
            if self.add_jar(&path, is_aux, &mut has_classes)? && before < self.copied.len() {
                used.push(path);
                continue;
            }
            let (kind, reason) = match (is_aux, has_classes) {
                (false, true) => (" ", "no new classes found"),
                (false, false) => (" ", "no classes found"),
                (true, true) => (" aux file ", "no new classes found"),
                (true, false) => (" aux file", "no classes found"),
            };
            self.err += &format!("Skipping{kind}{file}, {reason}{LINE_END}");
        }
        Ok(used)
    }

    /// `processZipEntries`
    fn add_jar(&mut self, path: &Path, is_aux: bool, has_classes: &mut bool) -> Result<bool, Stop> {
        let name = path.display().to_string();
        let mut refuse = |reason: &str| {
            self.out += &format!("{reason} '{name}'{LINE_END}");
            Ok(false)
        };
        let Ok(metadata) = path.metadata() else { return refuse("file not found:") };
        if metadata.is_dir() {
            return refuse("not readable:");
        }
        if metadata.len() == 0 {
            return refuse("empty zip file:");
        }
        let opened = Jar::open(path).and_then(|mut jar| Ok((jar.class_entries()?, jar)));
        let Ok((entries, mut jar)) = opened else { return refuse("Error processing") };

        let mut is_checked = is_aux;
        for entry in entries.iter().filter(|entry| has_usual_size(entry)) {
            let dotted = entry.name.replace('/', ".");
            if self.excludes(&dotted) {
                continue;
            }
            if !std::mem::replace(&mut is_checked, true)
                && self.is_misnamed(&mut jar, &entry.name)?
            {
                self.out += &format!("Class name mismatch for {} in {name}{LINE_END}", entry.name);
                return Ok(false);
            }
            let prefixes = self.options.prefixes.as_deref();
            if !is_aux && !prefixes.is_none_or(|prefixes| has_prefix(prefixes, &dotted)) {
                continue;
            }
            *has_classes = true;
            self.add_class(entry, &name, is_aux);
        }
        Ok(true)
    }

    pub(super) fn excludes(&mut self, dotted: &str) -> bool {
        let first = dotted.chars().next().map_or(0, u32::from);
        // As in `charAt`, which does not see supplementary characters.
        if first > 0xFFFF || !character::is_java_identifier_start(first) {
            return true;
        }
        let options = &self.options;
        let is_excluded = options.excluded_patterns.as_ref().is_some_and(|p| p.finds(dotted))
            || options.excluded_prefixes.as_deref().is_some_and(|p| has_prefix(p, dotted));
        if is_excluded {
            self.excluded.insert(dotted.to_owned());
        }
        is_excluded
    }

    /// `embeddedNameMismatch`
    fn is_misnamed(&mut self, jar: &mut Jar, name: &str) -> Result<bool, Stop> {
        let data = jar.read(name).ok().flatten();
        let data = data.ok_or_else(|| Stop::Unsupported(format!("cannot read {name}")))?;
        crate::bcel::check(&data, name).map_err(|failure| {
            if failure.is_io_error {
                return Stop::Unsupported(format!("cannot read {name}"));
            }
            Stop::Uncaught(failure.exception.called_by(&[
                &frame_of(".embeddedNameMismatch", 586),
                &frame_of("$1.handle", 368),
                &frame_of(".processZipEntries", 652),
                &frame_of(".execute", 351),
                MAIN,
            ]))
        })?;
        let class = crate::classfile::parse(&data);
        let class = class.map_err(|error| Stop::Unsupported(format!("cannot read {name}: {error}")))?;
        if name.strip_suffix(".class") == Some(&class.name) {
            return Ok(false);
        }
        let class_name = class.name.replace('/', ".");
        self.out += &format!("In {name} found {class_name}{LINE_END}");
        Ok(true)
    }

    fn add_class(&mut self, entry: &ClassEntry, file: &str, is_aux: bool) {
        let name = &entry.name;
        let time = entry.time.unwrap_or_default();
        let found = Copied { time, file: file.to_owned() };
        match self.copied.get_mut(name) {
            None => {
                self.copied.insert(name.clone(), found);
                if !is_aux {
                    self.to_analyze.push(name.clone());
                }
            }
            Some(copied) if !self.options.ignores_times && copied.time < time => {
                if !is_aux {
                    let old = &copied.file;
                    self.out += &format!(
                        "Found later version of {name}; switching from {old} to {file}{LINE_END}"
                    );
                }
                *copied = found;
            }
            Some(_) => {}
        }
    }

    fn summarize(&mut self, jars: usize, aux_jars: usize) {
        let all = self.copied.len();
        self.out += &format!("    # Zip/jar files: {jars:2}{LINE_END}");
        self.out += &format!("# aux Zip/jar files: {aux_jars:2}{LINE_END}");
        self.out += &format!("Unique class files: {all:6}{LINE_END}");
        if self.to_analyze.len() != all {
            self.out += &format!("  files to analyze: {:6}{LINE_END}", self.to_analyze.len());
        }
        if !self.excluded.is_empty() {
            self.out += &format!("   excluded  files: {:6}{LINE_END}", self.excluded.len());
        }
    }
}

pub(super) fn has_usual_size(entry: &ClassEntry) -> bool {
    (1..=LARGEST_CLASS).contains(&entry.size)
}

/// `File.lastModified`: zero for a missing file.
fn modified_millis(path: &Path) -> i64 {
    let modified = path.metadata().and_then(|metadata| metadata.modified()).ok();
    modified.map_or(0, |time| chrono::DateTime::<chrono::Utc>::from(time).timestamp_millis())
}
