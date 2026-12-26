//! Port of the class and package statistics in `ProjectStats` and `PackageStats`.

use std::collections::BTreeMap;

use super::XmlOutput;
use crate::bugs::{BugCollection, BugInstance};

/// Total at index 0, then one count per priority.
#[derive(Default, Clone, Copy)]
pub struct BugCounts([usize; 5]);

impl BugCounts {
    pub fn add(&mut self, bug: &BugInstance) {
        self.0[0] += 1;
        self.0[bug.priority.clamp(1, 4) as usize] += 1;
    }

    pub fn add_all(&mut self, other: &Self) {
        self.0.iter_mut().zip(other.0).for_each(|(count, more)| *count += more);
    }

    pub fn of_priority(&self, priority: usize) -> usize {
        self.0[priority]
    }

    pub fn total(&self) -> usize {
        self.0[0]
    }

    pub fn write_priorities(&self, xml: &mut XmlOutput) {
        for priority in (1..self.0.len()).rev().filter(|p| self.0[*p] > 0) {
            xml.attribute(&format!("priority_{priority}"), self.0[priority]);
        }
    }
}

pub struct ClassStats {
    pub source_file: String,
    is_interface: bool,
    pub size: usize,
    bugs: BugCounts,
}

#[derive(Default)]
pub struct PackageStats {
    size: usize,
    pub classes: BTreeMap<String, ClassStats>,
    bugs: BugCounts,
}

#[derive(Default)]
pub struct ProjectStats {
    pub packages: BTreeMap<String, PackageStats>,
    pub bugs: BugCounts,
}

impl PackageStats {
    fn class(&mut self, name: &str, source_file: &str) -> &mut ClassStats {
        self.classes.entry(name.to_owned()).or_insert_with(|| ClassStats {
            source_file: source_file.to_owned(),
            is_interface: false,
            size: 0,
            bugs: BugCounts::default(),
        })
    }
}

impl ProjectStats {
    /// `class_name` is dotted.
    pub fn add_class(&mut self, class_name: &str, source_file: &str, is_interface: bool, size: usize) {
        let package = self.package_of(class_name);
        package.size += size;
        let class = package.class(class_name, source_file);
        class.is_interface = is_interface;
        class.size = size;
    }

    pub fn add_bugs(&mut self, bugs: &BugCollection) {
        for bug in bugs.iter() {
            let source = bug.primary_source_line();
            let package = self.package_of(&source.class_name);
            package.class(&source.class_name, &source.source_file).bugs.add(bug);
            package.bugs.add(bug);
            self.bugs.add(bug);
        }
    }

    /// Classes seen by `FindBugsSummaryStats`; a class known only from its bugs does not count.
    pub fn total_classes(&self) -> usize {
        self.packages.values().flat_map(|p| p.classes.values()).filter(|c| c.size > 0).count()
    }

    /// Each class by name, with its source file and size.
    pub fn sizes(&self) -> impl Iterator<Item = (&str, &str, usize)> {
        let classes = self.packages.values().flat_map(|package| &package.classes);
        classes.map(|(name, class)| (name.as_str(), class.source_file.as_str(), class.size))
    }

    pub fn total_size(&self) -> usize {
        self.packages.values().map(|p| p.size).sum()
    }

    pub fn write_packages(&self, xml: &mut XmlOutput) {
        for (name, package) in self.packages.iter().filter(|(_, p)| p.size > 0) {
            xml.start_tag("PackageStats");
            xml.attribute("package", name);
            xml.attribute("total_bugs", package.bugs.total());
            xml.attribute("total_types", package.classes.len());
            xml.attribute("total_size", package.size);
            package.bugs.write_priorities(xml);
            xml.stop_tag();
            for (name, class) in package.classes.iter().filter(|(_, c)| c.size > 0) {
                xml.start_tag("ClassStats");
                xml.attribute("class", name);
                xml.attribute("sourceFile", &class.source_file);
                xml.attribute("interface", class.is_interface);
                xml.attribute("size", class.size);
                xml.attribute("bugs", class.bugs.total());
                class.bugs.write_priorities(xml);
                xml.stop_empty_tag();
            }
            xml.close_tag("PackageStats");
        }
    }

    fn package_of(&mut self, class_name: &str) -> &mut PackageStats {
        let package = class_name.rsplit_once('.').map_or("", |(package, _)| package);
        self.packages.entry(package.to_owned()).or_default()
    }
}
