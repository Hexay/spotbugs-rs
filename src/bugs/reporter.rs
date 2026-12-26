//! Collects what the detectors report, after `SuppressionMatcherBugReporter`.

use std::cell::{Ref, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use crate::analysis::{MissingClass, Problems};

use super::{BugCollection, BugInstance, Suppressions, EXP_PRIORITY};

const EXPERIMENTAL: &str = "EXPERIMENTAL";

/// The limits of the reports come later: a suppressed bug counts as a use of its suppression even
/// if no report would show it.
#[derive(Default)]
pub struct BugReporter {
    /// Grows while `NoteSuppressedWarnings` runs.
    pub suppressions: Suppressions,
    bugs: Vec<BugInstance>,
    /// What has reached the reports.
    reported: Option<Rc<RefCell<BugCollection>>>,
    problems: Rc<Problems>,
    /// Whether the current detector only runs because others need it. Nobody sees its bugs.
    pub is_forced: bool,
    /// `-adjustExperimental`
    pub lower_experimental: bool,
    /// `-dontCombineWarnings`
    pub keeps_similar_apart: bool,
    /// Short name of the running detector.
    pub detector: Option<&'static str>,
    /// By detector and name of the map.
    table_peaks: HashMap<(Option<&'static str>, &'static str), usize>,
}

impl BugReporter {
    pub fn new(reported: Option<Rc<RefCell<BugCollection>>>, problems: Rc<Problems>) -> Self {
        Self { reported, problems, ..Self::default() }
    }

    /// The most entries that a `HashMap` ever had which the detector uses again and again. Its
    /// table never shrinks.
    pub fn table_peak(&mut self, name: &'static str, len: usize) -> usize {
        let peak = self.table_peaks.entry((self.detector, name)).or_default();
        *peak = len.max(*peak);
        *peak
    }

    /// For a slashed name.
    pub fn report_missing_class(&self, name: impl AsRef<str>) {
        self.problems.miss_anywhere(name);
    }

    /// Reports a missing class like `report_missing_class`.
    pub fn check_class<T>(&self, found: Result<T, MissingClass>) -> Option<T> {
        self.problems.check_anywhere(found)
    }

    pub fn report(&mut self, mut bug: BugInstance) {
        bug.detector = self.detector;
        if self.lower_experimental && bug.pattern.category == EXPERIMENTAL {
            bug.priority = EXP_PRIORITY;
        }
        if !self.suppressions.suppress(&bug) && !self.is_forced {
            self.bugs.push(bug);
        }
    }

    /// `getBugCollection`
    pub fn reported(&self) -> Option<Ref<'_, BugCollection>> {
        self.reported.as_ref().map(|reported| reported.borrow())
    }

    /// The bugs since the last call, in the order of discovery.
    pub fn take(&mut self) -> Vec<BugInstance> {
        std::mem::take(&mut self.bugs)
    }

    /// Reports suppressions that were never used.
    pub fn finish(&mut self) {
        self.detector = None;
        self.is_forced = false;
        for bug in self.suppressions.useless_suppression_bugs() {
            self.report(bug);
        }
    }
}
