//! Port of `ProjectStats` for collections that are read from reports.

use std::collections::{BTreeMap, HashSet};
use std::time::Instant;

use super::package_stats::{PackageStats, Shared};
use crate::bugs::{BugCollection, BugInstance};
use crate::report::{
    summary_date, write_file_stats, write_measurements, write_profile, BugCounts, XmlOutput,
};

/// A clone shares the packages and the bug counts, but not the rest.
#[derive(Clone)]
pub struct ProjectStats {
    pub packages: Shared<BTreeMap<String, Shared<PackageStats>>>,
    pub bugs: Shared<BugCounts>,
    pub total_classes: i64,
    pub total_size: i64,
    pub referenced_classes: i64,
    size_of_packages: i64,
    classes_of_packages: i64,
    has_classes: bool,
    has_packages: bool,
    /// Epoch milliseconds.
    pub timestamp: i64,
    pub vm_version: Option<String>,
}

impl ProjectStats {
    pub fn new(timestamp: i64, vm_version: String) -> Self {
        Self {
            packages: Shared::default(),
            bugs: Shared::default(),
            total_classes: 0,
            total_size: 0,
            referenced_classes: 0,
            size_of_packages: 0,
            classes_of_packages: 0,
            has_classes: false,
            has_packages: false,
            timestamp,
            vm_version: Some(vm_version),
        }
    }

    pub fn code_size(&self) -> i64 {
        if self.size_of_packages > 0 { self.size_of_packages } else { self.total_size }
    }

    pub fn class_count(&self) -> i64 {
        if self.classes_of_packages > 0 { self.classes_of_packages } else { self.total_classes }
    }

    /// Makes the package if there is none.
    fn package(&self, name: &str) -> Shared<PackageStats> {
        self.packages.borrow_mut().entry(name.to_owned()).or_default().clone()
    }

    /// Whether `getClassStats` finds the class. As in the original, it finds none if the report has
    /// class statistics, and otherwise makes the package.
    pub fn finds_class(&self, name: &str) -> bool {
        !self.has_classes && self.package(package_of(name)).borrow().classes.contains_key(name)
    }

    pub fn source_files(&self) -> HashSet<String> {
        let mut files = HashSet::new();
        for package in self.packages.borrow().values() {
            let package = package.borrow();
            files.extend(package.classes.values().filter_map(|c| c.borrow().source_file.clone()));
        }
        files
    }

    /// A class from a report, whose size is part of that of the package already.
    pub fn add_class(&mut self, name: &str, source_file: Option<&str>, is_interface: bool, size: i64) {
        if !self.has_classes {
            self.total_classes = 0;
            self.total_size = 0;
        }
        self.has_classes = true;
        let class = self.package(package_of(name)).borrow_mut().class(name, source_file);
        let mut class = class.borrow_mut();
        class.is_interface = is_interface;
        class.size = size;
        self.total_classes += 1;
        self.total_size += size;
        self.classes_of_packages = 0;
        self.size_of_packages = 0;
    }

    pub fn put_package(&mut self, name: &str, class_count: i64, size: i64) {
        self.has_packages = true;
        let package = self.package(name);
        let mut package = package.borrow_mut();
        self.size_of_packages += size - package.size;
        self.classes_of_packages += class_count - package.class_count;
        package.class_count = class_count;
        package.size = size;
    }

    pub fn add_bug(&self, bug: &BugInstance) {
        let source = bug.primary_source_line();
        let package = self.package(package_of(&source.class_name));
        let mut package = package.borrow_mut();
        package.bugs.add(bug);
        let class = package.class(&source.class_name, Some(&source.source_file));
        class.borrow_mut().bugs.add(bug);
        self.bugs.borrow_mut().add(bug);
    }

    pub fn clear_bug_counts(&self) {
        *self.bugs.borrow_mut() = BugCounts::default();
        for package in self.packages.borrow().values() {
            let mut package = package.borrow_mut();
            package.bugs = BugCounts::default();
            package.classes.values().for_each(|c| c.borrow_mut().bugs = BugCounts::default());
        }
    }

    pub fn recompute_from_components(&mut self) {
        if !self.has_classes && !self.has_packages {
            return;
        }
        let mut bugs = BugCounts::default();
        (self.total_size, self.total_classes) = (0, 0);
        (self.size_of_packages, self.classes_of_packages) = (0, 0);
        for package in self.packages.borrow().values() {
            let mut package = package.borrow_mut();
            if self.has_classes {
                package.recompute();
            }
            self.total_size += package.size;
            self.total_classes += package.class_count;
            bugs.add_all(&package.bugs);
        }
        *self.bugs.borrow_mut() = bugs;
    }

    /// Classes whose name contains no match, or packages whose name does not start with one.
    pub fn purge_unmatched(&self, finds: impl Fn(&str) -> bool, starts: impl Fn(&str) -> bool) {
        let mut packages = self.packages.borrow_mut();
        if self.has_classes {
            packages.retain(|_, package| {
                let mut package = package.borrow_mut();
                package.classes.retain(|name, _| finds(name));
                !package.classes.is_empty()
            });
        } else if self.has_packages && packages.keys().any(|name| starts(name)) {
            packages.retain(|name, _| starts(name));
        }
    }

    /// Without class statistics it does nothing.
    pub fn retain_classes(&self, is_kept: impl Fn(&str) -> bool) {
        if self.has_classes {
            for package in self.packages.borrow().values() {
                package.borrow_mut().classes.retain(|name, _| is_kept(name));
            }
        }
    }

    pub fn clear_classes(&self) {
        self.packages.borrow().values().for_each(|p| p.borrow_mut().classes.clear());
    }

    /// The packages of `other` may be those of this one.
    pub fn add_stats(&mut self, other: &Self) {
        if self.total_size == self.size_of_packages {
            self.size_of_packages += other.code_size();
        }
        self.total_size += other.code_size();
        if self.total_classes == self.classes_of_packages {
            self.classes_of_packages += other.class_count();
        }
        self.total_classes += other.class_count();
        let more = *other.bugs.borrow();
        self.bugs.borrow_mut().add_all(&more);
        self.has_packages |= other.has_packages;
        self.has_classes |= other.has_classes;
        let added = other.packages.borrow().clone();
        for (name, added) in added {
            let known = self.packages.borrow().get(&name).cloned();
            let Some(package) = known else {
                self.packages.borrow_mut().insert(name, added);
                continue;
            };
            let classes = added.borrow().classes.clone();
            let mut package = package.borrow_mut();
            classes.iter().for_each(|(name, class)| package.add_shared(name, class));
        }
    }

    /// `ProjectStats.writeXML`. The version is that of the running JVM.
    pub fn write_xml(
        &self,
        xml: &mut XmlOutput,
        java_version: &str,
        started: Instant,
        bugs: Option<&BugCollection>,
    ) {
        let packages = self.packages.borrow();
        let counts = *self.bugs.borrow();
        xml.start_tag("FindBugsSummary");
        xml.attribute("timestamp", summary_date(self.timestamp));
        xml.attribute("total_classes", self.class_count());
        xml.attribute("referenced_classes", self.referenced_classes);
        xml.attribute("total_bugs", counts.total());
        xml.attribute("total_size", self.code_size());
        xml.attribute("num_packages", packages.len());
        xml.attribute("java_version", java_version);
        if let Some(version) = &self.vm_version {
            xml.attribute("vm_version", version);
        }
        write_measurements(xml, started);
        counts.write_priorities(xml);
        xml.stop_tag();
        if let Some(bugs) = bugs {
            let mut sizes = Vec::new();
            for package in packages.values() {
                for (name, class) in &package.borrow().classes {
                    let class = class.borrow();
                    let file = class.source_file.clone().unwrap_or_else(|| "null".to_owned());
                    sizes.push((name.clone(), file, class.size as usize));
                }
            }
            let sizes = sizes.iter().map(|(name, file, size)| (name.as_str(), file.as_str(), *size));
            write_file_stats(xml, sizes, bugs);
        }
        for (name, package) in packages.iter() {
            package.borrow().write_xml(xml, name);
        }
        write_profile(xml, true);
        xml.close_tag("FindBugsSummary");
    }
}

pub fn package_of(class_name: &str) -> &str {
    class_name.rsplit_once('.').map_or("", |(package, _)| package)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefers_the_totals_of_the_packages_until_there_are_classes() {
        let mut stats = ProjectStats::new(0, String::new());
        (stats.total_classes, stats.total_size) = (7, 70);
        stats.put_package("a", 2, 20);
        assert_eq!((stats.class_count(), stats.code_size()), (2, 20));
        stats.add_class("a.B", None, false, 5);
        assert_eq!((stats.class_count(), stats.code_size()), (1, 5));
    }

    #[test]
    fn clones_share_the_packages() {
        let stats = ProjectStats::new(0, String::new());
        let mut clone = stats.clone();
        clone.add_class("a.B", None, false, 5);
        assert_eq!(stats.packages.borrow().len(), 1);
        assert_eq!(stats.class_count(), 0);
        clone.add_stats(&stats);
        assert_eq!(stats.packages.borrow()["a"].borrow().classes.len(), 1);
    }
}
