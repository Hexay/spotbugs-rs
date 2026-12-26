//! Port of `PackageStats` for collections that are read from reports.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use crate::report::{BugCounts, XmlOutput};

/// The original shares these objects between a collection and those that are made from it.
pub type Shared<T> = Rc<RefCell<T>>;

pub struct ClassStats {
    pub source_file: Option<String>,
    pub is_interface: bool,
    pub size: i64,
    pub bugs: BugCounts,
}

#[derive(Default)]
pub struct PackageStats {
    pub size: i64,
    pub class_count: i64,
    pub classes: BTreeMap<String, Shared<ClassStats>>,
    pub bugs: BugCounts,
}

impl PackageStats {
    /// Also makes the number of classes that of the known ones.
    pub fn class(&mut self, name: &str, source_file: Option<&str>) -> Shared<ClassStats> {
        let class = self.classes.entry(name.to_owned()).or_insert_with(|| {
            Rc::new(RefCell::new(ClassStats {
                source_file: source_file.map(str::to_owned),
                is_interface: false,
                size: 0,
                bugs: BugCounts::default(),
            }))
        });
        let class = class.clone();
        self.class_count = self.classes.len() as i64;
        class
    }

    pub fn add_shared(&mut self, name: &str, class: &Shared<ClassStats>) {
        if self.classes.is_empty() {
            self.size = 0;
            self.class_count = 0;
        }
        self.size += class.borrow().size;
        self.classes.insert(name.to_owned(), class.clone());
    }

    /// `recomputeFromClassStats`
    pub fn recompute(&mut self) {
        self.bugs = BugCounts::default();
        self.class_count = self.classes.len() as i64;
        self.size = 0;
        for class in self.classes.values() {
            let class = class.borrow();
            self.bugs.add_all(&class.bugs);
            self.size += class.size;
        }
    }

    pub fn write_xml(&self, xml: &mut XmlOutput, name: &str) {
        if self.size == 0 {
            return;
        }
        let known = self.classes.len() as i64;
        xml.start_tag("PackageStats");
        xml.attribute("package", name);
        xml.attribute("total_bugs", self.bugs.total());
        xml.attribute("total_types", if known == 0 { self.class_count } else { known });
        xml.attribute("total_size", self.size);
        self.bugs.write_priorities(xml);
        xml.stop_tag();
        for (name, class) in &self.classes {
            class.borrow().write_xml(xml, name);
        }
        xml.close_tag("PackageStats");
    }
}

impl ClassStats {
    fn write_xml(&self, xml: &mut XmlOutput, name: &str) {
        if self.size == 0 {
            return;
        }
        xml.start_tag("ClassStats");
        xml.attribute("class", name);
        if let Some(source_file) = &self.source_file {
            xml.attribute("sourceFile", source_file);
        }
        xml.attribute("interface", self.is_interface);
        xml.attribute("size", self.size);
        xml.attribute("bugs", self.bugs.total());
        self.bugs.write_priorities(xml);
        xml.stop_empty_tag();
    }
}
