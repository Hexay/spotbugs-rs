//! The jars that `rejarForAnalysis` writes.

use std::fs::File;
use std::io::{BufWriter, ErrorKind, Write};
use std::path::{Path, PathBuf};

use super::rejar::{has_usual_size, Analysis, MAIN};
use super::rejar_options::{frame_of, has_prefix};
use crate::classpath::Jar;
use crate::cli::Stop;
use crate::java::{compare_strings, JavaException, NewEntry, ZipOutput, FRAMES_OF_WRITE, LINE_END};
use crate::project::java_path;

const LARGEST_AUXILIARY_JAR: usize = 29_999;

type Output = ZipOutput<BufWriter<File>>;

#[derive(Default)]
struct Outputs {
    /// With the first class of each, in the order of the names.
    analyzed: Vec<(String, Output)>,
    auxiliary: Option<Output>,
    auxiliary_jars: usize,
    auxiliary_classes: usize,
}

impl Analysis {
    pub(super) fn write_jars(&mut self, jars: &[PathBuf], aux_jars: &[PathBuf]) -> Result<(), Stop> {
        let is_split = self.is_over_limit(self.to_analyze.len());
        let mut outputs = Outputs::default();
        if self.to_analyze.len() < self.copied.len() || is_split {
            self.start_auxiliary(&mut outputs, 454)?;
        }
        self.start_analyzed(&mut outputs)?;
        for (jar, is_aux) in jars.iter().map(|jar| (jar, false)).chain(aux_jars.iter().map(|jar| (jar, true))) {
            let action = if is_aux { "Opening aux file" } else { "Reading" };
            self.err += &format!("{action} {}{LINE_END}", jar.display());
            self.copy_jar(jar, is_aux, is_split, &mut outputs)?;
        }
        let analyzed = outputs.analyzed.into_iter().map(|(_, jar)| jar);
        for jar in outputs.auxiliary.into_iter().chain(analyzed) {
            close(jar)?;
        }
        Ok(())
    }

    fn is_over_limit(&self, count: usize) -> bool {
        i32::try_from(count).unwrap_or(i32::MAX) > self.options.max_classes
    }

    /// Keeps packages together if there is little space left, and outer classes with their inner
    /// ones.
    fn start_analyzed(&mut self, outputs: &mut Outputs) -> Result<(), Stop> {
        let limit = self.options.max_classes;
        let mut names = self.to_analyze.clone();
        names.sort_by(|a, b| compare_strings(a, b));
        let mut count = i32::MAX;
        let mut before = (String::new(), String::new());
        for (index, name) in names.iter().enumerate() {
            let slash = name.rfind('/');
            let package = slash.map_or("", |end| without_last(&name[..end]));
            let dollar = name[slash.unwrap_or(0)..].find('$').map(|at| at + slash.unwrap_or(0));
            if dollar == Some(0) {
                return Err(Stop::Unsupported(format!("cannot rejar {name}")));
            }
            let outer = dollar.map_or(name.as_str(), |end| without_last(&name[..end]));
            let is_new = |last: &str, now: &str| index == 0 || last != now;
            if count > limit
                || count.wrapping_add(50) > limit && is_new(&before.1, outer)
                || count.wrapping_add(250) > limit && is_new(&before.0, package)
            {
                let jar = numbered("analyze", outputs.analyzed.len() + 1);
                self.out += &format!("Starting {jar}{LINE_END}");
                outputs.analyzed.push((name.clone(), self.create(&jar, 479)?));
                self.out += &format!("{name}{LINE_END} -> {jar}{LINE_END}");
                count = 0;
            }
            count = count.wrapping_add(1);
            before = (package.to_owned(), outer.to_owned());
        }
        Ok(())
    }

    fn start_auxiliary(&mut self, outputs: &mut Outputs, line: u32) -> Result<(), Stop> {
        outputs.auxiliary_jars += 1;
        let jar = numbered("auxiliary", outputs.auxiliary_jars);
        self.out += &format!("Starting {jar}{LINE_END}");
        outputs.auxiliary = Some(self.create(&jar, line)?);
        Ok(())
    }

    fn create(&self, name: &str, line: u32) -> Result<Output, Stop> {
        let path = java_path(&Path::new(self.options.output_dir.as_deref().unwrap_or(".")).join(name));
        let file = File::create(&path).map_err(|error| {
            let exception = JavaException::of_file(&path, &error, FRAMES_OF_WRITE);
            let callers = [frame_of(".createZipFile", 579), frame_of(".execute", line)];
            Stop::Uncaught(exception.called_by(&[&callers[0], &callers[1], MAIN]))
        })?;
        Ok(ZipOutput::new(BufWriter::new(file)))
    }

    /// Copies the classes that were chosen from this jar.
    fn copy_jar(
        &mut self,
        path: &Path,
        is_aux: bool,
        is_split: bool,
        outputs: &mut Outputs,
    ) -> Result<(), Stop> {
        let file = path.display().to_string();
        let mut jar = Jar::open(path).map_err(unsupported)?;
        for entry in jar.class_entries().map_err(unsupported)? {
            let dotted = entry.name.replace('/', ".");
            if !has_usual_size(&entry)
                || self.excludes(&dotted)
                || self.copied.get(&entry.name).is_none_or(|copied| copied.file != file)
            {
                continue;
            }
            if !is_aux && entry.name.contains("DefaultProblem.class") {
                self.out += &format!("{:>40} {file:>40}{LINE_END}", entry.name);
            }
            let is_analyzed =
                !is_aux && self.options.prefixes.as_deref().is_none_or(|p| has_prefix(p, &dotted));
            let data = jar.read(&entry.name).map_err(unsupported)?.unwrap_or_default();
            let time = entry.time.ok_or_else(|| {
                Stop::Unsupported(format!("the time of {} is no valid date", entry.name))
            })?;
            let new = NewEntry { name: &entry.name, time, extra: &entry.extra, comment: &entry.comment };
            let mut added = Ok(());
            if is_analyzed {
                let place = outputs.analyzed.partition_point(|(first, _)| {
                    compare_strings(first, &entry.name).is_le()
                });
                added = outputs.analyzed[place - 1].1.add(&new, &data);
            }
            if added.is_ok() && (!is_analyzed || is_split) && outputs.auxiliary.is_some() {
                outputs.auxiliary_classes += 1;
                if outputs.auxiliary_classes > LARGEST_AUXILIARY_JAR {
                    outputs.auxiliary_classes = 0;
                    outputs.auxiliary.take().map_or(Ok(()), close)?;
                    self.start_auxiliary(outputs, 351)?;
                }
                added = outputs.auxiliary.as_mut().map_or(Ok(()), |jar| jar.add(&new, &data));
            }
            match added {
                Err(error) if error.kind() == ErrorKind::InvalidData => {
                    self.out += &format!("Error processing '{file}'{LINE_END}");
                    return Ok(());
                }
                added => added.map_err(unsupported)?,
            }
        }
        Ok(())
    }
}

fn close(jar: Output) -> Result<(), Stop> {
    jar.close().and_then(|mut file| file.flush()).map_err(unsupported)
}

fn numbered(name: &str, number: usize) -> String {
    let number = if number == 1 { String::new() } else { number.to_string() };
    format!("{name}{number}.jar")
}

fn without_last(text: &str) -> &str {
    let mut chars = text.chars();
    chars.next_back();
    chars.as_str()
}

fn unsupported(error: std::io::Error) -> Stop {
    Stop::Unsupported(error.to_string())
}
