//! The exceptions that BCEL throws at a class file it cannot read.

use crate::java::JavaException;

pub type Read<T> = Result<T, Box<JavaException>>;

/// Adds the frames of the methods that called what failed.
pub trait At {
    /// `class` is one of the package `org.apache.bcel.classfile`.
    fn at(self, class: &str, method: &str, line: u32) -> Self;
    /// Of constructors that call each other, innermost first.
    fn init(self, class: &str, lines: &[u32]) -> Self;
}

impl<T> At for Read<T> {
    fn at(self, class: &str, method: &str, line: u32) -> Self {
        self.map_err(|e| {
            let frame = format!("org.apache.bcel.classfile.{class}.{method}({class}.java:{line})");
            Box::new(e.called_by(&[&frame]))
        })
    }

    fn init(self, class: &str, lines: &[u32]) -> Self {
        lines.iter().fold(self, |failed, &line| failed.at(class, "<init>", line))
    }
}

pub fn class_format<T>(message: &str) -> Read<T> {
    fail("org.apache.bcel.classfile.ClassFormatException", message, &[])
}

pub fn fail<T>(class: &str, message: &str, frames: &[&str]) -> Read<T> {
    Err(Box::new(JavaException::new(class, message, frames)))
}
