//! Port of the decorators for bug reporters in the core plugin, which `-bugReporters` enables.

use crate::bugs::BugInstance;

const PACKAGE: &str = "edu.umd.cs.findbugs.bugReporter.";
const MAX_RANK: i32 = 14;

#[derive(Default)]
pub struct Decorators {
    hidden_categories: Vec<&'static str>,
    has_max_rank: bool,
}

impl Decorators {
    /// By short or full name. Others are ignored.
    pub fn enable(&mut self, name: &str) {
        match name.strip_prefix(PACKAGE).unwrap_or(name) {
            "MaxRank14" => self.has_max_rank = true,
            // The list of packages for the selective one is missing in the original.
            "SuppressI18N" | "SelectivelySuppressI18N" => self.hidden_categories.push("I18N"),
            "SuppressMultithreaded" => self.hidden_categories.push("MT_CORRECTNESS"),
            "SuppressMalicious" => self.hidden_categories.push("MALICIOUS_CODE"),
            _ => {}
        }
    }

    pub fn hides(&self, bug: &BugInstance) -> bool {
        self.hidden_categories.contains(&bug.pattern.category.as_str())
            || self.has_max_rank && bug.rank() > MAX_RANK
    }
}
