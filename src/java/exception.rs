//! What a Java exception looks like when it is printed.

use std::io::{Error, ErrorKind};
use std::path::Path;
use std::sync::OnceLock;

use super::LINE_END;
use crate::installation;

/// The frames of `Files.newByteChannel` in Java 11 when a file cannot be opened.
macro_rules! frames_of_open {
    ($($caller:literal),*) => {
        if cfg!(windows) {
            &[
                "java.base/sun.nio.fs.WindowsException.translateToIOException(WindowsException.java:85)",
                "java.base/sun.nio.fs.WindowsException.rethrowAsIOException(WindowsException.java:103)",
                "java.base/sun.nio.fs.WindowsException.rethrowAsIOException(WindowsException.java:108)",
                "java.base/sun.nio.fs.WindowsFileSystemProvider.newByteChannel(WindowsFileSystemProvider.java:235)",
                $($caller),*
            ]
        } else {
            &[
                "java.base/sun.nio.fs.UnixException.translateToIOException(UnixException.java:92)",
                "java.base/sun.nio.fs.UnixException.rethrowAsIOException(UnixException.java:111)",
                "java.base/sun.nio.fs.UnixException.rethrowAsIOException(UnixException.java:116)",
                "java.base/sun.nio.fs.UnixFileSystemProvider.newByteChannel(UnixFileSystemProvider.java:219)",
                $($caller),*
            ]
        }
    };
}

/// Down to `Files.newInputStream`.
pub const FRAMES_OF_READ: &[&str] = frames_of_open![
    "java.base/java.nio.file.Files.newByteChannel(Files.java:371)",
    "java.base/java.nio.file.Files.newByteChannel(Files.java:422)",
    "java.base/java.nio.file.spi.FileSystemProvider.newInputStream(FileSystemProvider.java:420)",
    "java.base/java.nio.file.Files.newInputStream(Files.java:156)"
];

/// Down to `Files.newOutputStream`.
pub const FRAMES_OF_WRITE: &[&str] = frames_of_open![
    "java.base/java.nio.file.spi.FileSystemProvider.newOutputStream(FileSystemProvider.java:478)",
    "java.base/java.nio.file.Files.newOutputStream(Files.java:220)"
];

/// Corrects an exception's frames, given its class.
type Locator = fn(&str, &mut Vec<String>);

static LOCATOR: OnceLock<Locator> = OnceLock::new();

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct JavaException {
    /// `toString()`: the class and the message.
    pub text: String,
    /// Innermost first, as in Java 11. See `located_frames`.
    pub frames: Vec<String>,
    pub cause: Option<Box<JavaException>>,
    /// Whether the original throws one object again and again, which it logs once per message.
    pub is_kept: bool,
}

impl JavaException {
    pub fn new(class: &str, message: &str, frames: &[&str]) -> Self {
        let text = if message.is_empty() { class.to_owned() } else { format!("{class}: {message}") };
        let frames = frames.iter().map(|&f| f.to_owned()).collect();
        Self { text, frames, ..Self::default() }
    }

    pub fn kept(mut self) -> Self {
        self.is_kept = true;
        self
    }

    /// An `IOException` of `java.nio` about a file that cannot be opened.
    pub fn of_file(path: &Path, error: &Error, frames: &[&str]) -> Self {
        let class = match error.kind() {
            ErrorKind::NotFound => "java.nio.file.NoSuchFileException",
            ErrorKind::PermissionDenied => "java.nio.file.AccessDeniedException",
            _ => "java.nio.file.FileSystemException",
        };
        let path = path.display().to_string();
        let message = if cfg!(windows) {
            path.replace('/', "\\")
        } else if class.ends_with("FileSystemException") {
            let reason = error.to_string();
            format!("{path}: {}", reason.split(" (os error").next().unwrap_or_default())
        } else {
            path
        };
        Self::new(class, &message, frames)
    }

    /// Adds the frames of the callers, to the causes too.
    pub fn called_by(mut self, callers: &[&str]) -> Self {
        let frames = callers.iter().filter(|frame| installation::has_frame(frame));
        self.frames.extend(frames.map(|&frame| frame.to_owned()));
        self.cause = self.cause.map(|cause| Box::new(cause.called_by(callers)));
        self
    }

    /// Undoes the last `called_by`.
    pub fn without_callers(mut self, callers: &[&str]) -> Self {
        let count = callers.iter().filter(|frame| installation::has_frame(frame)).count();
        self.frames.truncate(self.frames.len().saturating_sub(count));
        self.cause = self.cause.map(|cause| Box::new(cause.without_callers(callers)));
        self
    }

    /// Puts a place before the class, as `TransformerException.printStackTrace` does.
    pub fn located(mut self, place: &str) -> Self {
        self.text.insert_str(0, place);
        self
    }

    pub fn caused_by(mut self, cause: JavaException) -> Self {
        self.cause = Some(Box::new(cause));
        self
    }

    pub fn class(&self) -> &str {
        self.text.split_once(": ").map_or(&self.text, |(class, _)| class)
    }

    pub fn message(&self) -> &str {
        self.text.split_once(": ").map_or("", |(_, message)| message)
    }

    pub fn set_locator(locator: Locator) {
        // There is only one.
        let _ = LOCATOR.set(locator);
    }

    /// The frames in the current version of Java.
    pub fn located_frames(&self) -> Vec<String> {
        let mut frames = self.frames.clone();
        if let Some(locate) = LOCATOR.get() {
            locate(self.class(), &mut frames);
        }
        frames
    }

    /// `printStackTrace`: frames that the cause shares with its consequence are only counted.
    pub fn stack_trace(&self) -> String {
        let mut out = String::new();
        self.write_trace(&mut out, &[]);
        out
    }

    fn write_trace(&self, out: &mut String, enclosing: &[String]) {
        let frames = self.located_frames();
        let pairs = frames.iter().rev().zip(enclosing.iter().rev());
        let shared = pairs.take_while(|(a, b)| a == b).count();
        out.push_str(&format!("{}{LINE_END}", self.text));
        for frame in &frames[..frames.len() - shared] {
            out.push_str(&format!("\tat {frame}{LINE_END}"));
        }
        if shared > 0 {
            out.push_str(&format!("\t... {shared} more{LINE_END}"));
        }
        if let Some(cause) = &self.cause {
            out.push_str("Caused by: ");
            cause.write_trace(out, &frames);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_shared_frames() {
        let cause = JavaException::new("B", "", &["b()", "main()"]);
        let trace = JavaException::new("A", "text", &["a()", "main()"]).caused_by(cause);
        let expected = "A: text\n\tat a()\n\tat main()\nCaused by: B\n\tat b()\n\t... 1 more\n";
        assert_eq!(trace.stack_trace().replace(LINE_END, "\n"), expected);
    }
}
