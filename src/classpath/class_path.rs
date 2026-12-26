use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::io::{Error, ErrorKind, Result};
use std::path::Path;

use super::builder::{ClassPathBuilder, FoundCodeBase};
use super::class_parser;
use super::code_base::{CodeBase, Content};
use crate::asm::References;
use crate::classfile::{self, ClassFile};
use crate::java::JavaException;

/// Lookup order: classes of the application, then the other code bases.
#[derive(Default)]
pub struct ClassPath {
    app_order: Vec<String>,
    app_classes: HashMap<String, Vec<u8>>,
    /// JDKs that were given as the application. None of their classes are analyzed.
    app_images: Vec<CodeBase>,
    code_bases: Vec<CodeBase>,
    disowned: HashSet<String>,
    /// Names of the code bases of the application.
    app_names: Vec<String>,
    broken_file: Option<BrokenFile>,
    /// Newest time of the application in epoch milliseconds.
    pub times: Vec<i64>,
}

/// What to analyze.
pub struct Input<'a> {
    pub files: &'a [String],
    pub aux_entries: &'a [String],
    pub java_home: &'a Path,
    pub scan_nested: bool,
}

/// A class file that was given itself and cannot be read, which stops the analysis.
#[derive(Debug)]
pub struct BrokenFile {
    path: String,
    pub exception: JavaException,
}

impl std::error::Error for BrokenFile {}

impl fmt::Display for BrokenFile {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{} is not a valid class file", self.path)
    }
}

/// What happens while the code bases are opened.
pub trait ScanObserver {
    /// Hears about every class of the application in entry order, including shadowed duplicates.
    fn references(&mut self) -> &mut dyn References;
    /// `place` is the code base and the name.
    fn invalid_class(&mut self, resource: &str, place: &str, exception: JavaException);
    fn unreadable_archive(&mut self, locator: String);
    fn finished_archive(&mut self);
}

impl ClassPath {
    pub fn open(input: &Input, observer: &mut dyn ScanObserver) -> Result<Self> {
        let mut path = Self::default();
        let observer = std::cell::RefCell::new(observer);
        let mut builder = ClassPathBuilder {
            scan_nested: input.scan_nested,
            on_archive: &mut || observer.borrow_mut().finished_archive(),
            on_unreadable: &mut |locator| observer.borrow_mut().unreadable_archive(locator),
            on_class: &mut |found, entry| path.add_class(found, entry, *observer.borrow_mut()),
        };
        let found = builder.build(input.files, input.aux_entries, input.java_home)?;
        // Only noticed after everything has been scanned.
        if let Some(file) = path.broken_file.take() {
            return Err(Error::new(ErrorKind::InvalidData, file));
        }
        for FoundCodeBase { code_base, is_app, entries } in found {
            if is_app {
                path.times.extend(code_base.times(&entries)?);
                path.app_names.push(code_base.name.clone());
                if matches!(code_base.content, Content::System(_)) {
                    path.app_images.push(code_base);
                }
            } else {
                path.code_bases.push(code_base);
            }
        }
        Ok(path)
    }

    /// Classes are keyed by their real name, and the first occurrence wins.
    fn add_class(
        &mut self,
        found: &mut FoundCodeBase,
        entry: &str,
        observer: &mut dyn ScanObserver,
    ) -> Result<()> {
        let code_base = &mut found.code_base;
        let (data, is_single) = match &code_base.content {
            Content::SingleFile { path, .. } => (std::fs::read(path)?, true),
            _ => (code_base.read(entry)?.unwrap_or_default(), false),
        };
        let place = if is_single { entry.to_owned() } else { format!("{}:{entry}", code_base.name) };
        let name = match class_parser::parse(&data, &place, observer.references()) {
            Ok(name) => name,
            Err(exception) if is_single => {
                if found.is_app && self.broken_file.is_none() {
                    self.broken_file = Some(BrokenFile { path: entry.to_owned(), exception });
                }
                return Ok(());
            }
            Err(exception) => {
                observer.invalid_class(entry, &place, exception);
                entry.strip_suffix(".class").unwrap_or(entry).to_owned()
            }
        };
        if let Content::SingleFile { resource, .. } = &mut code_base.content {
            *resource = Some(format!("{name}.class"));
        }
        if found.is_app && name != "module-info" && !self.app_classes.contains_key(&name) {
            self.app_order.push(name.clone());
            self.app_classes.insert(name, data);
        }
        Ok(())
    }

    pub fn app_classes(&self) -> &[String] {
        &self.app_order
    }

    pub fn is_app_class(&self, name: &str) -> bool {
        self.app_classes.contains_key(name) && !self.disowned.contains(name)
    }

    /// These no longer count as part of the application, but are still analyzed.
    pub fn disown_classes(&mut self, names: HashSet<String>) {
        self.disowned = names;
    }

    /// Leaves out broken classes from the analysis. They are still found.
    pub fn skip_classes(&mut self, names: &[String]) {
        self.app_order.retain(|name| !names.contains(name));
    }

    /// `ClassPathImpl.toString`
    pub fn description(&self) -> String {
        let named = self.code_bases.iter().filter(|code_base| !code_base.name.is_empty());
        let shown = named.map(|code_base| format!("*{} ", code_base.name));
        self.app_names.iter().map(|name| format!("{name} ")).chain(shown).collect()
    }

    /// Whether a class file of the application was found, broken or not. Looking up a class in a
    /// JDK counts, too, and that always happens.
    pub fn has_app_entries(&self) -> bool {
        !self.app_classes.is_empty() || !self.app_images.is_empty()
    }

    pub fn parse_class(&self, name: &str) -> Result<Option<ClassFile>> {
        let Some(data) = self.class_bytes(name)? else { return Ok(None) };
        let invalid = |e| Error::new(ErrorKind::InvalidData, format!("{name}: {e}"));
        classfile::parse(&data).map(Some).map_err(invalid)
    }

    pub fn class_bytes(&self, name: &str) -> Result<Option<Cow<'_, [u8]>>> {
        if let Some(data) = self.app_classes.get(name) {
            return Ok(Some(Cow::Borrowed(data)));
        }
        let resource = format!("{name}.class");
        for code_base in self.app_images.iter().chain(&self.code_bases) {
            let data = match &code_base.content {
                Content::System(image) => image.class_bytes(name)?.map(Cow::Borrowed),
                _ => code_base.read(&resource)?.map(Cow::Owned),
            };
            if data.is_some() {
                return Ok(data);
            }
        }
        Ok(None)
    }
}
