//! Class lookups across the whole class path, and the hierarchy searches built on them.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;

use super::subtypes::Resolved;
use super::members::field_access;
use super::type_hierarchy::{CommonSuperclasses, Supertypes};
use super::{MemberId, Problems, Program};
use crate::bcel::{self, Failure};
use crate::classfile::{self, ClassFile, MemberRef};
use crate::classpath::ClassPath;
use crate::fast_hash::FastMap;
use crate::java::{self, JavaException};

pub(super) const OBJECT: &str = "java/lang/Object";
const ACC_INTERFACE: u16 = 0x0200;
const ACC_STATIC: u16 = 0x0008;
const ACC_FINAL: u16 = 0x0010;
const ACC_VOLATILE: u16 = 0x0040;

/// Below `AnalysisCache.getClassAnalysis`, for a class that a detector asks for.
// TODO: the frames of the detector.
const LOOKUP_CALLERS: [&str; 2] = [
    "edu.umd.cs.findbugs.AnalysisCacheToRepositoryAdapter.loadClass(AnalysisCacheToRepositoryAdapter.java:92)",
    "org.apache.bcel.Repository.lookupClass(Repository.java:229)",
];

/// Some classes that BCEL fails to read are fine for ASM.
#[derive(Clone, Default)]
struct Loaded {
    class: Option<Rc<ClassFile>>,
    failure: Option<Rc<Failure>>,
}

pub struct Classes<'a> {
    path: &'a ClassPath,
    broken: &'a HashMap<String, JavaException>,
    loaded: RefCell<FastMap<String, Loaded>>,
    /// With the frames of whoever asked first.
    unparsable: RefCell<HashMap<String, Failure>>,
    pub(super) common_superclasses: CommonSuperclasses,
    pub(super) supertypes: Supertypes,
    pub(super) resolved: Resolved,
    pub problems: Rc<Problems>,
}

/// A class needed for an answer is not on the class path. The slashed name is empty if the
/// exception of the original does not have one, which makes reports of it do nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissingClass(Rc<str>);

impl MissingClass {
    pub fn new(name: &str) -> Self {
        Self(Rc::from(name))
    }

    pub fn unnamed() -> Self {
        Self::new("")
    }
}

impl AsRef<str> for MissingClass {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

/// The declaration of a field, whose class may be a supertype of the one asked for.
#[derive(Debug, Clone)]
pub struct FoundField {
    pub id: Rc<MemberId>,
    pub access: u16,
}

pub(super) type Lookup<T> = Result<T, MissingClass>;

impl FoundField {
    pub fn is_volatile(&self) -> bool {
        self.access & ACC_VOLATILE != 0
    }

    /// References to outer objects count as final, as in `FieldInfo`.
    pub fn is_final(&self) -> bool {
        self.access & ACC_FINAL != 0 || self.id.name.starts_with("this$")
    }

    pub fn is_reference(&self) -> bool {
        self.id.descriptor.starts_with(['L', '['])
    }
}

impl<'a> Classes<'a> {
    /// The graph of `Subtypes2` starts with the referenced classes.
    pub fn new(program: &'a Program) -> Self {
        let Program { path, referenced, missing, broken } = program;
        let problems = Problems::new(missing);
        Self {
            path,
            broken,
            loaded: RefCell::default(),
            unparsable: RefCell::default(),
            common_superclasses: Default::default(),
            supertypes: Default::default(),
            resolved: Resolved::new(referenced),
            problems: Rc::new(problems),
        }
    }

    /// `name` is slashed. Throws like `check`.
    pub fn get(&self, name: &str) -> Lookup<Rc<ClassFile>> {
        self.check(name);
        self.load(name).class.ok_or_else(|| MissingClass::new(name))
    }

    /// Throws for a class that ASM cannot read.
    pub fn check(&self, name: &str) {
        if let Some(exception) = self.broken.get(name) {
            java::throw(exception.clone().kept());
        }
    }

    /// `Repository.lookupClass`: a `JavaClass` of BCEL, for which it does not matter what ASM can
    /// read.
    pub fn java_class(&self, name: &str) -> Lookup<Rc<ClassFile>> {
        match self.parse_failure(name, &LOOKUP_CALLERS) {
            Some(Failure { exception, is_io_error: false }) => java::throw(exception),
            Some(_) => Err(MissingClass::new(name)),
            None => self.load(name).class.ok_or_else(|| MissingClass::new(name)),
        }
    }

    fn load(&self, name: &str) -> Loaded {
        if let Some(known) = self.loaded.borrow().get(name) {
            return known.clone();
        }
        let data = self.path.class_bytes(name).ok().flatten();
        let loaded = data.map_or_else(Loaded::default, |data| Loaded {
            class: classfile::parse(&data).ok().map(Rc::new),
            failure: bcel::analyze(&data, name).err().map(Rc::new),
        });
        self.loaded.borrow_mut().insert(name.to_owned(), loaded.clone());
        loaded
    }

    /// Why BCEL cannot read a class. `callers` are those of `AnalysisCache.getClassAnalysis`; the
    /// first ones stay in the exception.
    pub fn parse_failure(&self, name: &str, callers: &[&str]) -> Option<Failure> {
        let failure = self.load(name).failure?;
        let mut unparsable = self.unparsable.borrow_mut();
        let known = unparsable.entry(name.to_owned()).or_insert_with(|| Failure {
            exception: failure.exception.clone().called_by(callers),
            is_io_error: failure.is_io_error,
        });
        Some(known.clone())
    }

    pub fn has_broken(&self) -> bool {
        !self.broken.is_empty()
    }

    /// Whether asking for the class throws.
    pub fn is_broken(&self, name: &str) -> bool {
        self.broken.contains_key(name)
    }

    /// The direct supertypes in the graph of `Subtypes2`, which end at the first broken one.
    pub(super) fn linked_supertypes<'c>(
        &'c self,
        class: &'c ClassFile,
    ) -> impl Iterator<Item = &'c String> {
        let supertypes = class.superclass.iter().chain(&class.interfaces);
        supertypes.take_while(|name| !self.is_broken(name))
    }

    /// `resolveClassVertex`
    pub fn get_resolved(&self, name: &str) -> Lookup<Rc<ClassFile>> {
        self.resolve(name);
        self.get(name)
    }

    pub fn app_classes(&self) -> &[String] {
        self.path.app_classes()
    }

    /// `isApplicationClass`, which also adds the class to the graph of `Subtypes2`.
    pub fn is_app_class(&self, name: &str) -> bool {
        self.problems.check(self.get_resolved(name)).is_some() && self.path.is_app_class(name)
    }

    /// Nearest first, without the class itself.
    pub fn superclasses(&self, class: &ClassFile) -> Lookup<Vec<Rc<ClassFile>>> {
        let mut all: Vec<Rc<ClassFile>> = Vec::new();
        let mut next = self.superclass(class)?;
        while let Some(class) = next {
            if all.iter().any(|known| known.name == class.name) {
                return Err(MissingClass::unnamed());
            }
            next = self.superclass(&class)?;
            all.push(class);
        }
        Ok(all)
    }

    /// `JavaClass.getSuperClass`
    pub fn superclass(&self, class: &ClassFile) -> Lookup<Option<Rc<ClassFile>>> {
        match &class.superclass {
            Some(name) if class.name != OBJECT => self.java_class(name).map(Some),
            _ => Ok(None),
        }
    }

    /// `JavaClass.implementationOf`, which fails if any supertype is missing.
    pub fn implements(&self, name: &str, interface: &str) -> Lookup<bool> {
        self.java_class(name)?;
        Ok(name == interface || self.all_interfaces(name)?.iter().any(|i| i.name == interface))
    }

    /// `JavaClass.getAllInterfaces`, which includes the class itself if that is an interface.
    pub fn all_interfaces(&self, name: &str) -> Lookup<Vec<Rc<ClassFile>>> {
        let mut found = Vec::new();
        let mut seen = HashSet::new();
        let mut work = VecDeque::from([self.java_class(name)?]);
        while let Some(class) = work.pop_front() {
            if !seen.insert(class.name.clone()) {
                continue;
            }
            let superclass = self.superclass(&class)?;
            for name in &class.interfaces {
                work.push_back(self.java_class(name)?);
            }
            if class.access & ACC_INTERFACE == 0 {
                work.extend(superclass);
            } else {
                found.push(class);
            }
        }
        Ok(found)
    }

    /// `JavaClass.instanceOf`, which fails if any supertype is missing.
    pub fn is_instance(&self, name: &str, supertype: &str) -> Lookup<bool> {
        let class = self.java_class(name)?;
        let wanted = self.java_class(supertype)?;
        if name == supertype || self.superclasses(&class)?.iter().any(|c| c.name == supertype) {
            return Ok(true);
        }
        Ok(wanted.access & ACC_INTERFACE != 0 && self.implements(name, supertype)?)
    }

    /// `Subtypes2.instanceOf`. Missing supertypes only matter if they hide the answer.
    pub fn is_subtype(&self, name: &str, supertype: &str) -> bool {
        self.is_known_subtype(name, supertype).unwrap_or(false)
    }

    /// `JavaClass.getInterfaces`
    pub fn interfaces(&self, class: &ClassFile) -> Lookup<Vec<Rc<ClassFile>>> {
        class.interfaces.iter().map(|name| self.java_class(name)).collect()
    }

    /// `ClassInfo.findField`: a field, looked up in the superclasses and for static fields in the
    /// interfaces.
    pub fn find_field(&self, field: MemberRef, is_static: bool) -> Option<FoundField> {
        let class = self.get(field.class).ok()?;
        let is_match = |access: u16| (access & ACC_STATIC != 0) == is_static;
        let own = class.fields.iter().find(|f| {
            f.name == field.name && f.descriptor == field.descriptor && is_match(f.access)
        });
        if let Some(own) = own {
            let id = Rc::new(MemberId::declared(field, is_static));
            return Some(FoundField { id, access: field_access(own) });
        }
        let superclass = class.superclass.as_deref()?;
        // A missing superclass ends the search before the interfaces.
        self.get(superclass).ok()?;
        let interfaces = class.interfaces.iter().filter(|_| is_static).map(String::as_str);
        std::iter::once(superclass)
            .chain(interfaces)
            .map_while(|name| self.get(name).ok().map(|_| name))
            .find_map(|class| self.find_field(MemberRef { class, ..field }, is_static))
    }
}
