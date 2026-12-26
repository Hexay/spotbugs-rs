//! The parts of `java.io.File` that show in messages and reports.

use std::io::Result;
use std::path::{Path, PathBuf};

/// `new File(path).getPath()`: only separators change.
pub fn java_path(path: &Path) -> PathBuf {
    if !cfg!(windows) {
        return unix_path(path);
    }
    let text = path.to_string_lossy().replace('/', "\\");
    // Two at the start belong to the name of a server.
    let mut normal = String::with_capacity(text.len());
    for (index, character) in text.char_indices() {
        if character != '\\' || index < 2 || !normal.ends_with('\\') {
            normal.push(character);
        }
    }
    let is_root = normal.ends_with(":\\") || normal.len() < 2;
    PathBuf::from(if is_root { &normal } else { normal.trim_end_matches('\\') })
}

/// `UnixFileSystem.normalize`
fn unix_path(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    if !text.contains("//") && (text.len() < 2 || !text.ends_with('/')) {
        return path.to_owned();
    }
    let mut normal = String::with_capacity(text.len());
    for character in text.chars() {
        if character != '/' || !normal.ends_with('/') {
            normal.push(character);
        }
    }
    PathBuf::from(if normal.len() > 1 { normal.trim_end_matches('/') } else { &normal })
}

/// `File.getAbsolutePath`, which keeps `.` and `..`.
pub fn absolute_path(path: &str) -> Result<String> {
    let path = java_path(Path::new(path));
    let absolute = if path.is_absolute() { path } else { std::env::current_dir()?.join(path) };
    Ok(java_path(&absolute).display().to_string())
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn changes_only_separators() {
        let path = |text: &str| java_path(Path::new(text)).display().to_string();
        assert_eq!(path("a//b/../c/"), "a\\b\\..\\c");
        assert_eq!(path("//server/share//x"), "\\\\server\\share\\x");
        assert_eq!(path("C:/"), "C:\\");
        assert_eq!(absolute_path("C:/a/../b").unwrap(), "C:\\a\\..\\b");
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn removes_superfluous_separators() {
        let path = |text: &str| java_path(Path::new(text)).display().to_string();
        assert_eq!(path("a//b/../c/"), "a/b/../c");
        assert_eq!(path("//a\\b"), "/a\\b");
        assert_eq!(path("//"), "/");
        assert_eq!(path(""), "");
    }
}
