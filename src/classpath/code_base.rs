//! Ports of the classes of `classfile/impl` that hold resources, such as `ZipFileCodeBase`.

use std::cell::RefCell;
use std::collections::HashSet;
use std::hash::{BuildHasher, Hasher, RandomState};
use std::io::{Error, ErrorKind, Result};
use std::path::{Path, PathBuf, MAIN_SEPARATOR};
use std::time::UNIX_EPOCH;

use super::{JImage, Jar};
use crate::project::canonical_path;

pub enum Content {
    /// Missing or unreadable, which is no error.
    Empty,
    Directory(PathBuf),
    SingleFile {
        path: PathBuf,
        /// Known after the first scan.
        resource: Option<String>,
    },
    Archive(RefCell<Jar>),
    System(JImage),
}

pub struct CodeBase {
    /// The locator as text, such as `filesystem:C:\a.jar`.
    pub locator: String,
    /// What the file is called in messages.
    pub name: String,
    pub content: Content,
    /// Time of the file itself in epoch milliseconds. Unknown for nested archives.
    pub file_time: Option<i64>,
    pub is_nested: bool,
}

impl CodeBase {
    pub fn open(path: &str, java_home: &Path) -> Result<Self> {
        let file = PathBuf::from(path);
        if file.is_file() && path.ends_with(&format!("{MAIN_SEPARATOR}jrt-fs.jar")) {
            return Self::open_image(path, &file, java_home);
        }
        let content = if file.is_dir() {
            Content::Directory(file.clone())
        } else if !file.is_file() {
            Content::Empty
        } else if path.ends_with(".class") {
            Content::SingleFile { path: file.clone(), resource: None }
        } else {
            match Jar::open(&file) {
                Ok(jar) => Content::Archive(RefCell::new(jar)),
                Err(_) if starts_like_archive(&file) => {
                    // TODO: the original falls back to reading the entries in sequence.
                    let message = format!("cannot read the directory of the archive {path}");
                    return Err(Error::new(ErrorKind::Unsupported, message));
                }
                Err(_) => Content::Empty,
            }
        };
        Ok(Self {
            locator: format!("filesystem:{path}"),
            name: path.to_owned(),
            file_time: modified_millis(&file),
            content,
            is_nested: false,
        })
    }

    /// `JrtfsCodeBase`: the classes of the JDK that the file belongs to, or else of the current one.
    /// A scan finds none of them, because the original compares a whole path component to `.class`.
    fn open_image(path: &str, file: &Path, java_home: &Path) -> Result<Self> {
        let library = file.parent().filter(|parent| parent.ends_with("lib"));
        let modules = library.unwrap_or(&java_home.join("lib")).join("modules");
        Ok(Self {
            locator: format!("filesystem:{path}"),
            name: format!("JrtfsCodeBase [file={path}]"),
            content: Content::System(JImage::open(&modules)?),
            file_time: None,
            is_nested: false,
        })
    }

    /// `None` for what is no archive. Named like the temporary copy that the original unpacks, which the port does not need.
    pub fn open_nested(locator: String, data: Vec<u8>) -> Option<Self> {
        let content = Content::Archive(RefCell::new(Jar::from_bytes(data).ok()?));
        let number = RandomState::new().build_hasher().finish();
        let name = std::env::temp_dir().join(format!("spotbugs{number}.zip")).display().to_string();
        Some(Self { locator, name, content, file_time: None, is_nested: true })
    }

    pub fn read(&self, resource: &str) -> Result<Option<Vec<u8>>> {
        match &self.content {
            Content::Empty => Ok(None),
            Content::Directory(root) => read_file(&root.join(resource)),
            Content::SingleFile { path, resource: Some(own) } if own == resource => read_file(path),
            Content::SingleFile { .. } => Ok(None),
            Content::Archive(jar) => jar.borrow_mut().read(resource),
            Content::System(image) => {
                let name = resource.strip_suffix(".class");
                let data = name.map(|name| image.class_bytes(name)).transpose()?.flatten();
                Ok(data.map(<[u8]>::to_vec))
            }
        }
    }

    pub fn contains(&self, resource: &str) -> bool {
        match &self.content {
            Content::Archive(jar) => jar.borrow().contains(resource),
            _ => self.read(resource).is_ok_and(|data| data.is_some()),
        }
    }

    /// Names of all resources that a scan visits.
    pub fn entries(&self) -> Vec<String> {
        match &self.content {
            Content::Directory(root) => files_below(root),
            Content::Archive(jar) => jar.borrow().entry_names(),
            Content::Empty | Content::SingleFile { .. } | Content::System(_) => Vec::new(),
        }
    }

    /// Epoch milliseconds of the code base and its entries.
    pub fn times(&self, entries: &[String]) -> Result<Vec<i64>> {
        if self.is_nested {
            return Ok(Vec::new());
        }
        let mut times: Vec<i64> = match &self.content {
            Content::Directory(root) => {
                return Ok(entries.iter().filter_map(|e| modified_millis(&root.join(e))).collect())
            }
            Content::Archive(jar) => jar.borrow_mut().entry_times()?,
            _ => Vec::new(),
        };
        times.extend(self.file_time);
        Ok(times)
    }
}

/// Port of `RecursiveFileSearch`: files of a directory come before those of its subdirectories.
fn files_below(root: &Path) -> Vec<String> {
    let base = canonical_path(root);
    let mut seen = HashSet::from([base.clone()]);
    let mut directories = std::collections::VecDeque::from([(root.to_owned(), String::new())]);
    let mut files = Vec::new();
    while let Some((directory, prefix)) = directories.pop_front() {
        let Ok(children) = std::fs::read_dir(&directory) else { continue };
        for child in children.flatten() {
            let path = child.path();
            let name = format!("{prefix}{}", child.file_name().to_string_lossy());
            if !path.is_dir() {
                files.push(name);
                continue;
            }
            let canonical = canonical_path(&path);
            if canonical.starts_with(&base) && seen.insert(canonical) {
                directories.push_back((path, name + "/"));
            }
        }
    }
    files
}

fn read_file(path: &Path) -> Result<Option<Vec<u8>>> {
    match std::fs::read(path) {
        Ok(data) => Ok(Some(data)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

fn modified_millis(path: &Path) -> Option<i64> {
    let modified = path.metadata().ok()?.modified().ok()?;
    modified.duration_since(UNIX_EPOCH).ok().map(|time| time.as_millis() as i64)
}

fn starts_like_archive(path: &Path) -> bool {
    std::fs::read(path).is_ok_and(|data| data.starts_with(b"PK\x03\x04"))
}
