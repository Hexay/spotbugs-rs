//! Port of the `ClassParser` of BCEL 6.13.0, as far as it can fail: whether it can parse a class file.
//! It reads in the same order, to fail at the same place. Limits have the defaults of the properties.

mod annotations;
mod args;
mod attributes;
mod constants;
mod engine;
mod failure;
mod input;
mod module;
mod parser;
mod stack_map;
mod tables;

use crate::java::JavaException;
pub use engine::analyze;

#[derive(Debug, Clone)]
pub struct Failure {
    /// With the frames down to `ClassParser.parse`.
    pub exception: JavaException,
    /// Else it is a `RuntimeException`, such as BCEL's `ClassFormatException`.
    pub is_io_error: bool,
}

/// `new ClassParser(stream, file_name).parse()`
pub fn check(data: &[u8], file_name: &str) -> Result<(), Failure> {
    parser::parse(data, file_name).map_err(|exception| {
        let is_io_error = exception.class().starts_with("java.io.");
        Failure { exception: *exception, is_io_error }
    })
}

#[cfg(test)]
mod tests {
    use super::check;

    const HEADER: [u8; 8] = [0xCA, 0xFE, 0xBA, 0xBE, 0, 0, 0, 52];

    fn failure(content: &[u8]) -> (String, bool) {
        let failure = check(&[&HEADER, content].concat(), "A.class").unwrap_err();
        (failure.exception.text, failure.is_io_error)
    }

    #[test]
    fn explains_what_bcel_cannot_parse() {
        let text = check(b"just text", "A.class").unwrap_err().exception.text;
        assert!(text.ends_with("ClassFormatException: A.class is not a Java .class file"));
        assert_eq!(failure(&[0]), ("java.io.EOFException".to_owned(), true));
        let malformed = "java.io.UTFDataFormatException: malformed input around byte 1";
        assert_eq!(failure(&[0, 2, 1, 0, 2, b'a', 0xFF]), (malformed.to_owned(), true));
        let (text, is_io_error) = failure(&[0, 2, 2]);
        assert!(text.ends_with("Invalid byte tag in constant pool: 2") && !is_io_error);
    }

    #[test]
    fn accepts_a_small_class() {
        let constants = [0, 3, 1, 0, 1, b'A', 7, 0, 1];
        let rest = [0, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        assert!(check(&[&HEADER[..], &constants, &rest].concat(), "A.class").is_ok());
    }
}
