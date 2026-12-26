//! Port of `FindBugs2.buildReferencedClassSet` and `AnalysisContext.setAppClassList`.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::Result;

use super::DescriptorFactory;
use crate::asm::{self, Ignored, References, Relatives};
use crate::classpath::{ClassPath, Input, ScanObserver};
use crate::java::JavaException;

pub struct Program {
    pub path: ClassPath,
    /// Every interned class, in the original's iteration order.
    pub referenced: Vec<String>,
    /// Referenced classes that could not be found, in discovery order.
    pub missing: Vec<String>,
    /// Classes that ASM cannot read. The original throws the same exception at each who asks.
    pub broken: HashMap<String, JavaException>,
}

/// Hears about what cannot be read.
pub trait LoadObserver {
    fn finished_archive(&mut self);
    fn unreadable_archive(&mut self, locator: String);
    /// Found while the code bases are scanned.
    fn invalid_class(&mut self, resource: &str, place: &str, exception: JavaException);
    /// Found while the class is searched for references. Returns the exception with all frames.
    fn invalid_reference(&mut self, name: &str, exception: JavaException) -> JavaException;
    /// The same for a class that is only looked at when the supertypes are linked.
    fn invalid_relative(&self, exception: JavaException) -> JavaException;
    /// A class cannot be linked to its supertypes.
    fn unlinked_class(&mut self, name: &str, exception: &JavaException);
}

struct Interning<'a> {
    factory: DescriptorFactory,
    observer: &'a mut dyn LoadObserver,
}

impl ScanObserver for Interning<'_> {
    fn references(&mut self) -> &mut dyn References {
        &mut self.factory
    }

    fn invalid_class(&mut self, resource: &str, place: &str, exception: JavaException) {
        self.observer.invalid_class(resource, place, exception);
    }

    fn unreadable_archive(&mut self, locator: String) {
        self.observer.unreadable_archive(locator);
    }

    fn finished_archive(&mut self) {
        self.observer.finished_archive();
    }
}

impl Program {
    pub fn load(input: &Input, observer: &mut dyn LoadObserver) -> Result<Self> {
        let mut interning = Interning { factory: DescriptorFactory::default(), observer };
        let mut path = ClassPath::open(input, &mut interning)?;
        let Interning { mut factory, observer } = interning;
        let mut loading = Loading { path: &path, observer, known: HashMap::new() };
        let mut missing = loading.intern_supertypes(&mut factory)?;

        let is_broken = |name: &&String| matches!(loading.known.get(*name), Some(Known::Broken(_)));
        let skipped: Vec<String> = path.app_classes().iter().filter(is_broken).cloned().collect();
        skipped.iter().for_each(|name| factory.purge(name));
        let referenced: Vec<String> = factory.iter().cloned().collect();
        let reported: HashSet<String> = missing.iter().cloned().collect();
        for name in &referenced {
            if loading.is_missing(name)? && !reported.contains(name) {
                missing.push(name.clone());
            }
        }
        let foreign = loading.link(&referenced)?;
        let broken = loading.known.into_iter().filter_map(|(name, known)| match known {
            Known::Broken(exception) => Some((name, exception)),
            _ => None,
        });
        let broken = broken.collect();
        path.skip_classes(&skipped);
        path.disown_classes(foreign);
        Ok(Self { path, referenced, missing, broken })
    }

    /// The referenced classes without those that are missing.
    pub fn found(&self) -> impl Iterator<Item = &String> {
        let missing: HashSet<&String> = self.missing.iter().collect();
        self.referenced.iter().filter(move |name| !missing.contains(name))
    }
}

enum Known {
    Class(Relatives),
    Missing,
    Broken(JavaException),
    /// A class of the runtime image, which is taken to be valid.
    System,
}

struct Loading<'a> {
    path: &'a ClassPath,
    observer: &'a mut dyn LoadObserver,
    known: HashMap<String, Known>,
}

impl Loading<'_> {
    /// Interns everything reachable through supertypes and enclosing classes. Returns the classes
    /// that are missing.
    fn intern_supertypes(&mut self, factory: &mut DescriptorFactory) -> Result<Vec<String>> {
        let mut queued: HashSet<String> = self.path.app_classes().iter().cloned().collect();
        let mut work: VecDeque<String> = self.path.app_classes().iter().cloned().collect();
        let mut missing = Vec::new();
        while let Some(name) = work.pop_front() {
            let Some(data) = self.path.class_bytes(&name)? else {
                missing.push(name.clone());
                self.known.insert(name, Known::Missing);
                continue;
            };
            // TODO: the ClassNameMismatchException for a class with another name.
            let known = match asm::read_class(&data, factory) {
                Ok(class) => {
                    let related = class.superclass.iter().chain(&class.interfaces);
                    for related in related.chain(&class.enclosing) {
                        if queued.insert(related.clone()) {
                            work.push_back(related.clone());
                        }
                    }
                    Known::Class(class)
                }
                Err(e) => Known::Broken(self.observer.invalid_reference(&name, e)),
            };
            self.known.insert(name, known);
        }
        Ok(missing)
    }

    /// `XFactory.getXClass`
    fn know(&mut self, name: &str) -> Result<&Known> {
        if !self.known.contains_key(name) {
            let known = match self.path.class_bytes(name)? {
                None if name.ends_with("package-info") => Known::System,
                None => Known::Missing,
                Some(Cow::Borrowed(_)) if !self.path.is_app_class(name) => Known::System,
                Some(data) => match asm::read_class(&data, &mut Ignored) {
                    Ok(class) => Known::Class(class),
                    Err(e) => Known::Broken(self.observer.invalid_relative(e)),
                },
            };
            self.known.insert(name.to_owned(), known);
        }
        Ok(&self.known[name])
    }

    fn is_missing(&mut self, name: &str) -> Result<bool> {
        Ok(matches!(self.know(name)?, Known::Missing))
    }

    /// `setAppClassList`. Returns the classes that do not count as part of the application, because
    /// one of their supertypes is broken.
    fn link(&mut self, referenced: &[String]) -> Result<HashSet<String>> {
        let mut foreign = HashSet::new();
        if !self.known.values().any(|known| matches!(known, Known::Broken(_))) {
            return Ok(foreign);
        }
        let mut graph = Graph::default();
        for name in referenced {
            if let Some(exception) = graph.add(name, self)? {
                self.observer.unlinked_class(name, &exception);
                foreign.insert(name.clone());
            }
        }
        Ok(foreign)
    }
}

/// What matters of the inheritance graph while it is built.
#[derive(Default)]
struct Graph {
    vertices: HashSet<String>,
    finished: HashSet<String>,
}

impl Graph {
    /// `addClassAndGetClassVertex`, which returns the exception that ends it early.
    fn add(&mut self, name: &str, loading: &mut Loading) -> Result<Option<JavaException>> {
        if let Known::Broken(exception) = loading.know(name)? {
            return Ok(Some(exception.clone()));
        }
        self.vertices.insert(name.to_owned());
        let mut work = VecDeque::from([name.to_owned()]);
        while let Some(name) = work.pop_front() {
            if self.finished.contains(&name) {
                continue;
            }
            let supertypes: Vec<String> = match loading.know(&name)? {
                Known::Class(class) => class.superclass.iter().chain(&class.interfaces).cloned(),
                _ => continue,
            }
            .collect();
            for supertype in supertypes {
                if self.vertices.contains(&supertype) {
                    continue;
                }
                if let Known::Broken(exception) = loading.know(&supertype)? {
                    return Ok(Some(exception.clone()));
                }
                self.vertices.insert(supertype.clone());
                work.push_back(supertype);
            }
            self.finished.insert(name);
        }
        Ok(None)
    }
}
