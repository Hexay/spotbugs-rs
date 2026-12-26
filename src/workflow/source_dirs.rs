//! Port of the search for source directories in `SetBugDatabaseInfo`.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf, MAIN_SEPARATOR, MAIN_SEPARATOR_STR};

use super::collection::Collection;
use super::stats::package_of;
use crate::java::{string_hash, JavaHash, JavaHashMap};
use crate::project::{absolute_path, java_path, SourceFinder};

/// `java.io.File`
#[derive(PartialEq, Eq)]
struct File(String);

impl JavaHash for File {
    fn java_hash(&self) -> i32 {
        const SALT: i32 = 1234321;
        let path = if cfg!(windows) { self.0.to_lowercase() } else { self.0.clone() };
        string_hash(&path) ^ SALT
    }
}

/// The directories below `roots` that have the missing sources of a report.
pub fn find_source_dirs(collection: &Collection, roots: &[String]) -> std::io::Result<Vec<String>> {
    let missing = missing_files(collection);
    let mut found = JavaHashMap::<String, ()>::new();
    for root in roots {
        for file in java_files(java_path(Path::new(root))).keys() {
            let name = Path::new(&file.0).file_name().unwrap_or_default().to_string_lossy();
            for source in missing.get(&*name).into_iter().flatten() {
                if let Some(dir) = absolute_path(&file.0)?.strip_suffix(source.as_str()) {
                    found.insert(dir.to_owned(), ());
                }
            }
        }
    }
    let dirs: Vec<String> = found.keys().cloned().collect();
    let is_inside = |dir: &String| dirs.iter().any(|other| dir != other && dir.starts_with(other));
    Ok(dirs.iter().filter(|dir| !is_inside(dir)).cloned().collect())
}

/// By name, with their packages.
fn missing_files(collection: &Collection) -> HashMap<String, HashSet<String>> {
    let (sources, _) = SourceFinder::new(&collection.project.source_dirs);
    let mut missing = HashMap::<String, HashSet<String>>::new();
    for bug in collection.bugs.iter() {
        let line = bug.primary_source_line();
        if sources.find(line).is_none() {
            let package = package_of(&line.class_name).replace('.', MAIN_SEPARATOR_STR);
            let path = format!("{package}{MAIN_SEPARATOR}{}", line.source_file);
            missing.entry(line.source_file.clone()).or_default().insert(path);
        }
    }
    missing
}

/// `RecursiveSearchForJavaFiles.search`
fn java_files(root: PathBuf) -> JavaHashMap<File, ()> {
    let mut found = JavaHashMap::new();
    let mut work = std::collections::VecDeque::from([root]);
    while let Some(dir) = work.pop_front() {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.to_string_lossy().ends_with(".java") {
                found.insert(File(path.display().to_string()), ());
            } else if path.is_dir() {
                work.push_back(path);
            }
        }
    }
    found
}
