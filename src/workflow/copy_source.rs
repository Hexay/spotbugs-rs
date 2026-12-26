//! Port of `workflow/CopyBuggySource`: `copyBuggySource`.

use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use flate2::write::ZlibEncoder;
use flate2::Compression;

use super::collection::Collection;
use super::Run;
use crate::bugs::{BugAnnotation, SourceLine};
use crate::classpath::Jar;
use crate::cli::Stop;
use crate::java::{JavaException, NewEntry, ZipOutput, FRAMES_OF_WRITE, LINE_END};
use crate::project::{guessed_path, java_path, SourceFinder};

const MAIN: &str = "edu.umd.cs.findbugs.workflow.CopyBuggySource.main(CopyBuggySource.java:86)";

/// `SrcKind`
enum Target {
    Directory(PathBuf),
    Zip(ZipOutput<File>),
    /// A zip file that is compressed as a whole.
    PackedZip(ZipOutput<ZlibEncoder<File>>),
}

struct Copier {
    sources: SourceFinder,
    target: Target,
    /// Names of files that were found.
    seen: HashSet<PathBuf>,
    missing: HashSet<PathBuf>,
    failed_dirs: HashSet<PathBuf>,
    copied: usize,
}

struct Source {
    data: Vec<u8>,
    modified: SystemTime,
}

pub fn main(run: &Run, args: &[String]) -> Result<i32, Stop> {
    let [report, target] = args else {
        print!("Usage: <cmd>   <bugs.xml> <destinationSrc>{LINE_END}");
        return Ok(0);
    };
    let frame = "edu.umd.cs.findbugs.workflow.CopyBuggySource.<init>(CopyBuggySource.java:104)";
    let collection = Collection::load(run, Some(report))
        .map_err(|error| error.uncaught(frame).called_by(&[MAIN]))?;
    let (sources, _) = SourceFinder::new(&collection.project.source_dirs);
    let mut copier = Copier {
        sources,
        target: Target::open(java_path(Path::new(target)))?,
        seen: HashSet::new(),
        missing: HashSet::new(),
        failed_dirs: HashSet::new(),
        copied: 0,
    };
    let annotations = collection.bugs.iter().flat_map(|bug| &bug.annotations);
    let mut lines = annotations.filter_map(line_of).filter(|line| !line.is_unknown());
    lines.try_for_each(|line| copier.copy_once(line))?;
    let Copier { missing, copied, target, .. } = copier;
    target.close().map_err(|error| Stop::Unsupported(error.to_string()))?;
    print!("All done. {} files not found, {copied} files copied{LINE_END}", missing.len());
    Ok(0)
}

impl Target {
    fn open(path: PathBuf) -> Result<Self, Stop> {
        if path.is_dir() {
            return Ok(Self::Directory(path));
        }
        let create = |line: u32| {
            File::create(&path).map_err(|error| {
                let class = "edu.umd.cs.findbugs.workflow.CopyBuggySource";
                let caller = format!("{class}.<init>(CopyBuggySource.java:{line})");
                let exception = JavaException::of_file(&path, &error, FRAMES_OF_WRITE);
                Stop::Uncaught(exception.called_by(&[&caller, MAIN]))
            })
        };
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if !path.exists() && name.ends_with(".zip") {
            return Ok(Self::Zip(ZipOutput::new(create(115)?)));
        }
        if !path.exists() && name.ends_with(".z0p.gz") {
            let packed = ZlibEncoder::new(create(118)?, Compression::default());
            return Ok(Self::PackedZip(ZipOutput::with_level(packed, Compression::none())));
        }
        let message = format!("Invalid src destination: {}", path.display());
        let frames = [
            "edu.umd.cs.findbugs.workflow.CopyBuggySource$SrcKind.get(CopyBuggySource.java:68)",
            "edu.umd.cs.findbugs.workflow.CopyBuggySource.<init>(CopyBuggySource.java:109)",
            MAIN,
        ];
        let class = "java.lang.IllegalArgumentException";
        Err(Stop::Uncaught(JavaException::new(class, &message, &frames)))
    }

    fn close(self) -> io::Result<()> {
        match self {
            Self::Directory(_) => Ok(()),
            Self::Zip(zip) => zip.close()?.flush(),
            Self::PackedZip(zip) => zip.close()?.finish()?.flush(),
        }
    }
}

fn line_of(annotation: &BugAnnotation) -> Option<&SourceLine> {
    match annotation {
        BugAnnotation::Class(class) => Some(&class.source_lines),
        BugAnnotation::Method(method) => method.source_lines.as_ref(),
        BugAnnotation::Field(field) => Some(&field.source_lines),
        BugAnnotation::Type(kind) => kind.source_lines.as_ref(),
        BugAnnotation::SourceLine(line) => Some(line),
        _ => None,
    }
}

impl Copier {
    /// `copySourceForAnnotation`
    fn copy_once(&mut self, line: &SourceLine) -> Result<(), Stop> {
        let name = java_path(Path::new(&guessed_path(line)));
        let Some(file) = self.sources.find(line) else {
            if self.missing.insert(name.clone()) {
                print!("Did not find {}{LINE_END}", name.display());
            }
            return Ok(());
        };
        if !self.seen.insert(name.clone()) {
            return Ok(());
        }
        let source = match self.sources.archive_of(line) {
            Some(archive) => Source::in_archive(archive, &file),
            None => Source::in_directory(Path::new(&file)),
        };
        let is_copied = source.and_then(|source| self.write(&name, &source));
        let is_copied = is_copied
            .map_err(|error| Stop::Unsupported(format!("Problem copying {}: {error}", name.display())))?;
        if is_copied {
            print!("Copied {}{LINE_END}", name.display());
            self.copied += 1;
        }
        Ok(())
    }

    fn write(&mut self, name: &Path, source: &Source) -> io::Result<bool> {
        let entry_name = name.display().to_string();
        let entry = NewEntry { name: &entry_name, time: 0, extra: &[], comment: "" };
        let dir = match &mut self.target {
            Target::Directory(dir) => dir,
            Target::Zip(zip) => return zip.add(&entry, &source.data).map(|()| true),
            Target::PackedZip(zip) => return zip.add(&entry, &source.data).map(|()| true),
        };
        let copy = dir.join(name);
        if copy.exists() {
            print!("{} already exists{LINE_END}", copy.display());
            return Ok(false);
        }
        let parent = copy.parent().unwrap_or(dir).to_owned();
        if fs::create_dir_all(&parent).is_err() {
            if self.failed_dirs.insert(parent.clone()) {
                print!("Can't create directory for {}{LINE_END}", parent.display());
            }
            return Ok(false);
        }
        let mut file = File::create(copy)?;
        file.write_all(&source.data)?;
        file.set_modified(source.modified)?;
        Ok(true)
    }
}

impl Source {
    fn in_directory(path: &Path) -> io::Result<Self> {
        Ok(Self { data: fs::read(path)?, modified: path.metadata()?.modified()? })
    }

    fn in_archive(archive: &Path, name: &str) -> io::Result<Self> {
        let mut jar = Jar::open(archive)?;
        let data = jar.read(name)?.ok_or(io::ErrorKind::NotFound)?;
        let millis = jar.entry_time(name).and_then(|time| u64::try_from(time).ok()).unwrap_or_default();
        Ok(Self { data, modified: SystemTime::UNIX_EPOCH + Duration::from_millis(millis) })
    }
}
