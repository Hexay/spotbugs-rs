//! Port of the inheritance graph in `Subtypes2`, which knows the referenced classes and those that
//! questions about types were asked for so far.

use std::cell::{OnceCell, Ref, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;

use super::classes::{Classes, MissingClass, OBJECT};
use crate::fast_hash::FastSet;
use crate::java::JavaHashMap;

const ACC_INTERFACE: u16 = 0x0200;
const MAX_REMEMBERED: usize = 500;

/// The classes that `Subtypes2.resolveClassVertex` was called for.
#[derive(Default)]
pub(super) struct Resolved {
    referenced: Vec<String>,
    /// All vertices of the graph, those of missing classes too.
    seen: RefCell<FastSet<String>>,
    /// Without those that were in the graph already.
    in_order: RefCell<Vec<String>>,
    /// Missing supertypes of the referenced classes, which got into the graph without a report.
    missing_from_start: OnceCell<HashSet<String>>,
}

// TODO: leave out application classes with methods that throw "Stub!".
pub struct Subtypes {
    referenced: Vec<String>,
    graph: RefCell<Graph>,
    remembered: RefCell<Remembered>,
}

#[derive(Default)]
struct Graph {
    /// By supertype, in the order in which the original adds the edges.
    direct: HashMap<String, Vec<String>>,
    /// Slashed names of the classes that were found.
    classes: HashSet<String>,
    has_referenced: bool,
    /// How many of the resolved classes it has.
    resolved: usize,
}

/// `subtypeSetMap`, whose answers do not grow with the graph. Drops the least recently used one.
#[derive(Default)]
struct Remembered {
    answers: HashMap<String, (u64, Rc<Vec<String>>)>,
    clock: u64,
}

impl Resolved {
    pub fn new(referenced: &[String]) -> Self {
        let seen = referenced.iter().cloned().collect();
        Self { referenced: referenced.to_vec(), seen: RefCell::new(seen), ..Self::default() }
    }

    fn is_new(&self, name: &str) -> bool {
        let mut seen = self.seen.borrow_mut();
        !seen.contains(name) && seen.insert(name.to_owned())
    }
}

impl Classes<'_> {
    /// `optionallyResolveClassVertex`, which reports a missing class only the first time.
    pub(super) fn resolve(&self, name: &str) {
        // The broken ones never get into the graph, so asking for them fails every time.
        if !self.is_broken(name) && !self.resolved.is_new(name) {
            return;
        }
        self.resolved.in_order.borrow_mut().push(name.to_owned());
        let find = |name: &str| {
            let is_new = |missing: &MissingClass| !self.missing_from_start().contains(missing.as_ref());
            self.get(name).map_err(|missing| is_new(&missing).then(|| self.problems.miss(missing))).ok()
        };
        let mut work = VecDeque::from_iter(find(name));
        while let Some(class) = work.pop_front() {
            for name in self.linked_supertypes(&class) {
                if self.resolved.is_new(name) {
                    work.extend(find(name));
                }
            }
        }
    }

    fn missing_from_start(&self) -> &HashSet<String> {
        self.resolved.missing_from_start.get_or_init(|| {
            let mut missing = HashSet::new();
            let referenced = || self.resolved.referenced.iter().filter(|name| !self.is_broken(name));
            let mut seen: HashSet<String> = referenced().cloned().collect();
            let mut work: Vec<_> = referenced().filter_map(|name| self.get(name).ok()).collect();
            while let Some(class) = work.pop() {
                for name in self.linked_supertypes(&class) {
                    match self.get(name) {
                        Ok(class) if seen.insert(name.clone()) => work.push(class),
                        Ok(_) => {}
                        Err(_) => _ = missing.insert(name.clone()),
                    }
                }
            }
            missing
        })
    }
}

impl Subtypes {
    pub fn new(referenced: Vec<String>) -> Self {
        Self { referenced, graph: RefCell::default(), remembered: RefCell::default() }
    }

    /// `getXClassCollection`, as slashed names.
    pub fn classes(&self, classes: &Classes) -> HashSet<String> {
        self.graph(classes).classes.clone()
    }

    /// `getDirectSubtypes`, in the order of the original's `HashSet`.
    pub fn direct(&self, classes: &Classes, name: &str) -> Vec<String> {
        classes.resolve(name);
        in_set_order(self.graph(classes).subtypes(name).iter().cloned())
    }

    /// `getSubtypes`, which includes the class itself.
    pub fn all(&self, classes: &Classes, name: &str) -> HashSet<String> {
        self.all_in_order(classes, name).iter().cloned().collect()
    }

    pub fn all_in_order(&self, classes: &Classes, name: &str) -> Rc<Vec<String>> {
        if let Some(known) = self.remembered.borrow_mut().get(name) {
            return known;
        }
        classes.resolve(name);
        let found = Rc::new(self.graph(classes).all_subtypes(name));
        self.remembered.borrow_mut().insert(name, found.clone());
        found
    }

    /// `hasKnownSubclasses`, which unlike `all` is not remembered.
    pub fn has_subclass(&self, classes: &Classes, name: &str) -> bool {
        classes.resolve(name);
        self.graph(classes).all_subtypes(name).iter().any(|subtype| {
            classes.get(subtype).is_ok_and(|class| class.access & ACC_INTERFACE == 0)
        })
    }

    fn graph(&self, classes: &Classes) -> Ref<'_, Graph> {
        self.graph.borrow_mut().update(&self.referenced, classes);
        self.graph.borrow()
    }
}

impl Graph {
    fn subtypes(&self, supertype: &str) -> &[String] {
        self.direct.get(supertype).map_or(&[], Vec::as_slice)
    }

    fn all_subtypes(&self, name: &str) -> Vec<String> {
        let mut found = JavaHashMap::new();
        let mut work = VecDeque::from([name]);
        while let Some(name) = work.pop_front() {
            if !found.contains_key(&name.to_owned()) {
                work.extend(self.subtypes(name).iter().map(String::as_str));
                found.insert(name.to_owned(), ());
            }
        }
        let mut copy = JavaHashMap::for_set_copy(found.len());
        for name in found.keys() {
            copy.insert(name.clone(), ());
        }
        copy.keys().cloned().collect()
    }

    fn update(&mut self, referenced: &[String], classes: &Classes) {
        if !self.has_referenced {
            self.has_referenced = true;
            referenced.iter().for_each(|name| self.add_class(classes, name));
        }
        let resolved = classes.resolved.in_order.borrow();
        for name in &resolved[self.resolved..] {
            self.add_class(classes, name);
        }
        self.resolved = resolved.len();
    }

    /// `addClassAndGetClassVertex`, which ends at the first broken class.
    fn add_class(&mut self, classes: &Classes, name: &str) {
        if classes.is_broken(name) {
            return;
        }
        let mut work = VecDeque::from([name.to_owned()]);
        while let Some(name) = work.pop_front() {
            if self.classes.contains(&name) {
                continue;
            }
            let Ok(class) = classes.get(&name) else { continue };
            self.classes.insert(name.clone());
            if class.access & ACC_INTERFACE != 0 {
                self.add_edge(&name, OBJECT);
            }
            for supertype in class.superclass.iter().chain(&class.interfaces) {
                if classes.is_broken(supertype) {
                    return;
                }
                self.add_edge(&name, supertype);
                work.push_back(supertype.clone());
            }
        }
    }

    fn add_edge(&mut self, subtype: &str, supertype: &str) {
        let subtypes = self.direct.entry(supertype.to_owned()).or_default();
        if !subtypes.iter().any(|known| known == subtype) {
            subtypes.push(subtype.to_owned());
        }
    }
}

impl Remembered {
    fn get(&mut self, name: &str) -> Option<Rc<Vec<String>>> {
        self.clock += 1;
        let (used, answer) = self.answers.get_mut(name)?;
        *used = self.clock;
        Some(answer.clone())
    }

    fn insert(&mut self, name: &str, answer: Rc<Vec<String>>) {
        self.clock += 1;
        self.answers.insert(name.to_owned(), (self.clock, answer));
        if self.answers.len() > MAX_REMEMBERED {
            let eldest = self.answers.iter().min_by_key(|(_, (used, _))| *used);
            let eldest = eldest.map(|(name, _)| name.clone());
            eldest.and_then(|name| self.answers.remove(&name));
        }
    }
}

fn in_set_order(names: impl Iterator<Item = String>) -> Vec<String> {
    let mut set = JavaHashMap::new();
    for name in names {
        set.insert(name, ());
    }
    set.keys().cloned().collect()
}
