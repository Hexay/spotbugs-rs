//! What goes wrong during the analysis, as the static methods of `AnalysisContext` report it.

use std::cell::{Cell, RefCell};

use super::MissingClass;
use crate::java::JavaException;

#[derive(Default)]
pub struct Problems {
    /// Dotted, in the order of discovery.
    missing: RefCell<Vec<String>>,
    errors: RefCell<Vec<(String, Option<JavaException>)>>,
    in_app_class: Cell<bool>,
}

impl Problems {
    /// `missing` are slashed names.
    pub fn new(missing: &[String]) -> Self {
        let this = Self::default();
        missing.iter().for_each(|name| this.miss_anywhere(name));
        this
    }

    /// `setClassBeingAnalyzed`: outside of application classes, most lookups fail silently.
    pub fn enter_class(&self, is_app_class: bool) {
        self.in_app_class.set(is_app_class);
    }

    /// `clearClassBeingAnalyzed`
    pub fn leave_class(&self) {
        self.in_app_class.set(false);
    }

    /// `AnalysisContext.reportMissingClass`, for a slashed name.
    pub fn miss(&self, name: impl AsRef<str>) {
        if self.in_app_class.get() && !name.as_ref().ends_with("package-info") {
            self.miss_anywhere(name);
        }
    }

    /// `BugReporter.reportMissingClass`, for a slashed name.
    pub fn miss_anywhere(&self, name: impl AsRef<str>) {
        let name = name.as_ref().replace('/', ".");
        let mut missing = self.missing.borrow_mut();
        if is_worth_reporting(&name) && !missing.contains(&name) {
            missing.push(name);
        }
    }

    /// Reports a missing class like `miss`.
    pub fn check<T>(&self, found: Result<T, MissingClass>) -> Option<T> {
        found.map_err(|missing| self.miss(missing)).ok()
    }

    /// Reports a missing class like `miss_anywhere`.
    pub fn check_anywhere<T>(&self, found: Result<T, MissingClass>) -> Option<T> {
        found.map_err(|missing| self.miss_anywhere(missing)).ok()
    }

    /// `AnalysisContext.logError`
    pub fn log(&self, message: String) {
        self.errors.borrow_mut().push((message, None));
    }

    pub fn log_exception(&self, message: String, exception: JavaException) {
        let mut errors = self.errors.borrow_mut();
        let is_kept = exception.is_kept;
        let error = (message, Some(exception));
        if !is_kept || !errors.contains(&error) {
            errors.push(error);
        }
    }

    pub fn missing_classes(&self) -> Vec<String> {
        self.missing.borrow().clone()
    }

    pub fn take_errors(&self) -> Vec<(String, Option<JavaException>)> {
        self.errors.take()
    }
}

/// `isValidMissingClassMessage`, for a dotted name.
fn is_worth_reporting(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('[')
        && !name.ends_with(".package-info")
        && name != "java.lang.Synthetic"
}
