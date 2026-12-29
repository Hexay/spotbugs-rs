//! What the original throws for a file that does not exist, when it does not use `java.nio`.

use std::io::{Error, ErrorKind};
use std::path::Path;

use crate::cli::Stop;
use crate::java::JavaException;

const OPEN: [&str; 4] = [
    "java.base/java.io.FileInputStream.open0(Native Method)",
    "java.base/java.io.FileInputStream.open(FileInputStream.java:219)",
    "java.base/java.io.FileInputStream.<init>(FileInputStream.java:157)",
    "java.base/java.io.FileInputStream.<init>(FileInputStream.java:112)",
];

// TODO: on Linux and macOS the first six are others.
const OPEN_ZIP: [&str; 13] = [
    "java.base/sun.nio.fs.WindowsException.translateToIOException(WindowsException.java:85)",
    "java.base/sun.nio.fs.WindowsException.rethrowAsIOException(WindowsException.java:103)",
    "java.base/sun.nio.fs.WindowsException.rethrowAsIOException(WindowsException.java:108)",
    "java.base/sun.nio.fs.WindowsFileAttributeViews$Basic.readAttributes(WindowsFileAttributeViews.java:53)",
    "java.base/sun.nio.fs.WindowsFileAttributeViews$Basic.readAttributes(WindowsFileAttributeViews.java:38)",
    "java.base/sun.nio.fs.WindowsFileSystemProvider.readAttributes(WindowsFileSystemProvider.java:198)",
    "java.base/java.nio.file.Files.readAttributes(Files.java:1764)",
    "java.base/java.util.zip.ZipFile$Source.get(ZipFile.java:1420)",
    "java.base/java.util.zip.ZipFile$CleanableResource.<init>(ZipFile.java:743)",
    "java.base/java.util.zip.ZipFile$CleanableResource.get(ZipFile.java:860)",
    "java.base/java.util.zip.ZipFile.<init>(ZipFile.java:258)",
    "java.base/java.util.zip.ZipFile.<init>(ZipFile.java:187)",
    "java.base/java.util.zip.ZipFile.<init>(ZipFile.java:158)",
];

/// `ERROR_PATH_NOT_FOUND`
const NO_DIRECTORY: i32 = 3;

/// Of `new FileInputStream`.
pub fn of_stream(path: &str, error: &Error) -> Result<JavaException, Stop> {
    known(path, error)?;
    let reason = match error.raw_os_error() {
        _ if !cfg!(windows) => "No such file or directory",
        Some(NO_DIRECTORY) => "The system cannot find the path specified",
        _ => "The system cannot find the file specified",
    };
    let message = format!("{path} ({reason})");
    Ok(JavaException::new("java.io.FileNotFoundException", &message, &OPEN))
}

/// Of `new ZipFile`.
pub fn of_zip(path: &str, error: &Error) -> Result<JavaException, Stop> {
    known(path, error)?;
    Ok(JavaException::of_file(Path::new(path), error, &OPEN_ZIP))
}

fn known(path: &str, error: &Error) -> Result<(), Stop> {
    match error.kind() {
        ErrorKind::NotFound => Ok(()),
        _ => Err(Stop::Unsupported(format!("cannot read {path}: {error}"))),
    }
}
