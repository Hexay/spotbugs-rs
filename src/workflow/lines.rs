//! Text files that list one thing per line.

use std::fs::File;
use std::io::Read;
use std::path::Path;

use crate::cli::Stop;
use crate::java::{JavaException, FRAMES_OF_READ};

/// By way of `UTF8.fileReader`. An exception gets the frames of the callers from `raise`.
pub fn read_lines(
    file: &str,
    raise: impl FnOnce(JavaException) -> JavaException,
) -> Result<Vec<String>, Stop> {
    let opened = File::open(file).map_err(|error| {
        let exception = JavaException::of_file(Path::new(file), &error, FRAMES_OF_READ);
        let reader = "edu.umd.cs.findbugs.charsets.UTF8.fileReader(UTF8.java:87)";
        Stop::Uncaught(raise(exception.called_by(&[reader])))
    })?;
    lines_of(opened)
}

pub fn lines_of(mut source: impl Read) -> Result<Vec<String>, Stop> {
    let mut text = String::new();
    source.read_to_string(&mut text).map_err(|error| Stop::Unsupported(error.to_string()))?;
    Ok(text.lines().map(str::to_owned).collect())
}
