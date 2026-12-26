//! What `ClassPathBuilder` and `buildReferencedClassSet` log about broken files.

use super::class_errors::{reference_exception, relative_exception, scan_exception};
use super::{ErrorLog, Progress};
use crate::analysis::LoadObserver;
use crate::java::JavaException;

pub struct LoadLog<'a> {
    pub errors: &'a mut ErrorLog,
    pub progress: &'a mut Progress,
}

impl LoadObserver for LoadLog<'_> {
    fn finished_archive(&mut self) {
        self.progress.finish_archive();
    }

    // TODO: the text and frames of the exception.
    fn unreadable_archive(&mut self, locator: String) {
        let exception = JavaException::new("java.io.IOException", "", &[]);
        self.errors.log_exception(format!("Cannot open codebase {locator}"), exception);
    }

    fn invalid_class(&mut self, resource: &str, place: &str, exception: JavaException) {
        let message = format!("Invalid class resource {resource} in {place}");
        self.errors.log_exception(message, scan_exception(exception));
    }

    fn invalid_reference(&mut self, name: &str, exception: JavaException) -> JavaException {
        let message = format!("Error scanning {name} for referenced classes");
        let exception = reference_exception(exception);
        self.errors.log_exception(message, exception.clone());
        exception
    }

    fn invalid_relative(&self, exception: JavaException) -> JavaException {
        relative_exception(exception)
    }

    fn unlinked_class(&mut self, name: &str, exception: &JavaException) {
        self.errors.log_exception(format!("Unable to get XClass for {name}"), exception.clone());
    }
}
