//! The unchecked exceptions that ASM throws at a class file it cannot read.

use crate::java::JavaException;

pub type Read<T> = Result<T, Box<JavaException>>;

/// Adds the frame of a method of `ClassReader` that called what failed.
pub trait At {
    fn at(self, method: &str, line: u32) -> Self;
}

impl<T> At for Read<T> {
    fn at(self, method: &str, line: u32) -> Self {
        self.map_err(|e| {
            let frame = format!("org.objectweb.asm.ClassReader.{method}(ClassReader.java:{line})");
            Box::new(e.called_by(&[&frame]))
        })
    }
}

pub fn illegal_argument(message: &str) -> Box<JavaException> {
    exception("java.lang.IllegalArgumentException", message, &[])
}

pub fn out_of_bounds(index: i64, length: usize) -> Box<JavaException> {
    let message = format!("Index {index} out of bounds for length {length}");
    exception("java.lang.ArrayIndexOutOfBoundsException", &message, &[])
}

pub fn negative_size(size: i32) -> Box<JavaException> {
    exception("java.lang.NegativeArraySizeException", &size.to_string(), &[])
}

pub fn null_pointer(frames: &[&str]) -> Box<JavaException> {
    exception("java.lang.NullPointerException", "", frames)
}

pub fn class_cast(message: &str) -> Box<JavaException> {
    exception("java.lang.ClassCastException", message, &[])
}

pub fn too_deep(message: &str) -> Box<JavaException> {
    exception("org.objectweb.asm.LimitExceededException", message, &[])
}

fn exception(class: &str, message: &str, frames: &[&str]) -> Box<JavaException> {
    Box::new(JavaException::new(class, message, frames))
}
