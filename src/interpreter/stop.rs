//! Why a method does not return.

use std::rc::Rc;

use super::value::Object;
use crate::classfile::reader::ParseError;

pub enum Stop {
    Thrown(Rc<Object>),
    /// An exception that the current instruction throws; it becomes an object where that is.
    Raised { class: &'static str, message: Option<String> },
    /// A `LinkageError`, with its simple name. The program cannot catch it here.
    Linkage { class: &'static str, message: Option<String> },
    /// The answer of the original is not known.
    Unsupported(String),
}

pub type Run<T> = Result<T, Stop>;

impl Stop {
    pub fn unsupported(what: impl Into<String>) -> Self {
        Self::Unsupported(what.into())
    }

    pub fn raised(class: &'static str, message: impl Into<String>) -> Self {
        Self::Raised { class, message: Some(message.into()) }
    }

    pub fn null_pointer() -> Self {
        Self::Raised { class: "java/lang/NullPointerException", message: None }
    }
}

impl From<ParseError> for Stop {
    fn from(error: ParseError) -> Self {
        Self::Unsupported(error.to_string())
    }
}
