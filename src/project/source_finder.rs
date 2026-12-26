//! Port of `ba/SourceFinder` for directories and archives. Files are never downloaded.

use std::collections::HashSet;
use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf, MAIN_SEPARATOR_STR};

use zip::ZipArchive;

use super::has_url_protocol;
use crate::bugs::{SourceLine, UNKNOWN_SOURCE_FILE};

enum Repository {
    Directory(String),
    /// With its entries.
    Archive(PathBuf, HashSet<String>),
}

#[derive(Default)]
pub struct SourceFinder(Vec<Repository>);

impl SourceFinder {
    /// Also returns the messages about what cannot be read. Missing entries are left out silently.
    // TODO: the original logs an IOException for a broken archive.
    pub fn new(source_dirs: &[String]) -> (Self, Vec<String>) {
        let mut found = Vec::new();
        let mut errors = Vec::new();
        for name in source_dirs {
            let is_archive = [".zip", ".jar", ".z0p.gz"].iter().any(|end| name.ends_with(end));
            let path = Path::new(name);
            if !has_url_protocol(name) && !path.exists() {
                continue;
            }
            let repository = if is_archive {
                archive_entries(path).map(|names| Repository::Archive(path.to_owned(), names))
            } else {
                path.is_dir().then(|| Repository::Directory(name.clone()))
            };
            match repository {
                Some(repository) => found.push(repository),
                None => errors.push(format!("Unable to load {name}")),
            }
        }
        (Self(found), errors)
    }

    /// `findSourceFile(...).getFullFileName()`: below its source directory, or the archive entry.
    pub fn find(&self, line: &SourceLine) -> Option<String> {
        let name = guessed_path(line);
        self.0.iter().find_map(|repository| match repository {
            Repository::Directory(base) => file_in(base, &name),
            Repository::Archive(_, entries) => entries.contains(&name).then(|| name.clone()),
        })
    }

    /// The archive that `find` takes the file from.
    pub fn archive_of(&self, line: &SourceLine) -> Option<&Path> {
        let name = guessed_path(line);
        let found = self.0.iter().find_map(|repository| match repository {
            Repository::Directory(base) => file_in(base, &name).map(|_| None),
            Repository::Archive(path, names) => names.contains(&name).then_some(Some(path)),
        });
        found.flatten().map(PathBuf::as_path)
    }

    /// `SourceLineAnnotation.getRealSourcePath`
    pub fn real_path(&self, line: &SourceLine) -> String {
        let known = line.source_file != UNKNOWN_SOURCE_FILE;
        let found = if known { self.find(line) } else { None };
        found.map_or_else(|| line.source_path(), |file| canonical_path(Path::new(&file)))
    }

    /// `getBase`: the first directory with the file.
    pub fn base_of(&self, line: &SourceLine) -> Option<&str> {
        let name = guessed_path(line);
        self.0.iter().find_map(|repository| match repository {
            Repository::Directory(base) => file_in(base, &name).map(|_| base.as_str()),
            Repository::Archive(..) => None,
        })
    }

    /// The directory and the path of the source file of a stack frame. `ArtifactLocation` looks
    /// for the directory from the first occurrence of the package in the path.
    pub fn place_of(&self, package: &str, file: &str) -> Option<(&str, String)> {
        let folder = package.replace('.', MAIN_SEPARATOR_STR);
        let name = Path::new(&folder).join(file).display().to_string();
        let in_directories = |name: &str| {
            self.0.iter().find_map(|repository| match repository {
                Repository::Directory(base) => Some((base.as_str(), file_in(base, name)?)),
                Repository::Archive(..) => None,
            })
        };
        let (_, path) = in_directories(&name)?;
        let (base, _) = in_directories(&path[path.find(&folder)?..])?;
        Some((base, path))
    }
}

fn file_in(base: &str, name: &str) -> Option<String> {
    let name = name.replace('/', MAIN_SEPARATOR_STR);
    let file = format!("{base}{MAIN_SEPARATOR_STR}{name}");
    Path::new(&file).exists().then_some(file)
}

/// `getOrGuessSourceFile` below its package.
pub fn guessed_path(line: &SourceLine) -> String {
    if line.source_file != UNKNOWN_SOURCE_FILE {
        return line.source_path();
    }
    let path = line.class_name.replace('.', "/");
    let start = path.rfind('/').map_or(0, |i| i + 1);
    let end = path[start..].find('$').map_or(path.len(), |i| start + i);
    format!("{}.java", &path[..end])
}

/// `File.getCanonicalPath`, without the prefix that Windows needs for long paths.
pub fn canonical_path(path: &Path) -> String {
    let path = std::fs::canonicalize(path)
        .or_else(|_| std::path::absolute(path))
        .unwrap_or_else(|_| path.to_owned());
    let text = path.display().to_string();
    text.strip_prefix(r"\\?\").map(str::to_owned).unwrap_or(text)
}

fn archive_entries(path: &Path) -> Option<HashSet<String>> {
    let archive = ZipArchive::new(BufReader::new(File::open(path).ok()?)).ok()?;
    let names = archive.file_names().map(str::to_owned).collect();
    Some(names)
}
