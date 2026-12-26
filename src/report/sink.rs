//! Where reports go. Several can share a stream, and the first one to finish closes it.

use std::fs::File;
use std::io::{self, BufWriter, Write};
use std::path::Path;

use flate2::write::GzEncoder;

use crate::java::gzip_output;

pub enum Sink {
    Stdout,
    File(BufWriter<File>),
    Gzip(GzEncoder<BufWriter<File>>),
    /// What is written after the end is lost, as with a closed `PrintStream`.
    Closed,
}

impl Sink {
    /// Creates or truncates the file.
    pub fn create(path: &Path, compress: bool) -> io::Result<Self> {
        let file = BufWriter::new(File::create(path)?);
        Ok(if compress { Self::Gzip(gzip_output(file)) } else { Self::File(file) })
    }

    pub fn write(&mut self, text: &str) -> io::Result<()> {
        match self {
            Self::Stdout => {
                print!("{text}");
                Ok(())
            }
            Self::File(file) => file.write_all(text.as_bytes()),
            Self::Gzip(file) => file.write_all(text.as_bytes()),
            Self::Closed => Ok(()),
        }
    }

    pub fn close(&mut self) -> io::Result<()> {
        match std::mem::replace(self, Self::Closed) {
            Self::Stdout => {
                let _ = io::stdout().flush();
                Ok(())
            }
            Self::File(mut file) => file.flush(),
            Self::Gzip(file) => file.finish()?.flush(),
            Self::Closed => Ok(()),
        }
    }
}
