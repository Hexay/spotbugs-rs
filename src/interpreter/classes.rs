//! Loaded classes, their members and supertypes.

use std::cell::{Cell, OnceCell, RefCell};
use std::rc::Rc;

use super::stop::{Run, Stop};
use super::value::{Object, Value};
use crate::classfile::{ClassFile, Member};

pub const OBJECT: &str = "java/lang/Object";
pub const STRING: &str = "java/lang/String";
pub const THROWABLE: &str = "java/lang/Throwable";
pub const ACC_STATIC: u16 = 0x0008;
pub const ACC_ABSTRACT: u16 = 0x0400;
const ACC_INTERFACE: u16 = 0x0200;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Progress {
    Loaded,
    /// Or being initialized.
    Initialized,
    Failed,
}

pub struct Class {
    /// Slashed, or an array descriptor.
    pub name: String,
    /// Nothing for arrays and for classes that the interpreter makes up.
    pub file: Option<Rc<ClassFile>>,
    pub superclass: Option<Rc<Class>>,
    interfaces: Vec<Rc<Class>>,
    /// Descriptors of the instance fields, those of the superclass first.
    pub layout: Vec<String>,
    /// The names of the own instance fields, which are the last ones of the layout.
    own_fields: Vec<String>,
    static_names: Vec<String>,
    pub statics: RefCell<Vec<Value>>,
    pub progress: Cell<Progress>,
    pub mirror: OnceCell<Rc<Object>>,
}

#[derive(Clone)]
pub struct Method {
    pub class: Rc<Class>,
    pub file: Rc<ClassFile>,
    index: usize,
}

impl Method {
    pub fn member(&self) -> &Member {
        &self.file.methods[self.index]
    }

    pub fn has(&self, access: u16) -> bool {
        self.member().access & access != 0
    }
}

/// Packages of the JDK, whose classes the loader looks for first.
pub fn is_platform_class(name: &str) -> bool {
    const PACKAGES: [&str; 5] = ["java/", "jdk/", "sun/", "com/sun/", "javax/"];
    PACKAGES.iter().any(|package| name.starts_with(package)) && !is_annotation_class(name)
}

/// Those that the loader takes from the class path of SpotBugs.
pub fn is_annotation_class(name: &str) -> bool {
    name.starts_with("javax/annotation") || name.starts_with("jakarta/annotation")
}

impl Class {
    pub fn new(name: &str, superclass: Option<Rc<Class>>, interfaces: Vec<Rc<Class>>) -> Self {
        Self {
            name: name.to_owned(),
            file: None,
            layout: superclass.as_ref().map_or_else(Vec::new, |class| class.layout.clone()),
            superclass,
            interfaces,
            own_fields: Vec::new(),
            static_names: Vec::new(),
            statics: RefCell::default(),
            progress: Cell::new(Progress::Initialized),
            mirror: OnceCell::new(),
        }
    }

    pub fn add_fields(&mut self, file: &ClassFile) {
        for field in &file.fields {
            if field.access & ACC_STATIC != 0 {
                self.static_names.push(field.name.clone());
                self.statics.get_mut().push(Value::default_of(&field.descriptor));
            } else {
                self.own_fields.push(field.name.clone());
                self.layout.push(field.descriptor.clone());
            }
        }
    }

    pub fn is_interface(&self) -> bool {
        self.file.as_ref().is_some_and(|file| file.access & ACC_INTERFACE != 0)
    }

    pub fn is_enum(&self) -> bool {
        self.superclass.as_ref().is_some_and(|superclass| superclass.name == "java/lang/Enum")
    }

    pub fn slot_of(&self, class: &str, name: &str) -> Run<usize> {
        let mut next = Some(self);
        while let Some(owner) = next {
            let index = owner.own_fields.iter().position(|field| field == name);
            if let Some(index) = index.filter(|_| owner.name == class) {
                return Ok(owner.layout.len() - owner.own_fields.len() + index);
            }
            next = owner.superclass.as_deref();
        }
        Err(Stop::unsupported(format!("no field {class}.{name}")))
    }

    pub fn static_slot(&self, name: &str) -> Option<usize> {
        self.static_names.iter().position(|field| field == name)
    }

    /// The class that declares a field, starting here.
    pub fn declaring(self: &Rc<Self>, name: &str, is_static: bool) -> Option<Rc<Class>> {
        let names = if is_static { &self.static_names } else { &self.own_fields };
        if names.iter().any(|field| field == name) {
            return Some(self.clone());
        }
        self.supertypes().find_map(|supertype| supertype.declaring(name, is_static))
    }

    fn supertypes(&self) -> impl Iterator<Item = &Rc<Class>> {
        self.interfaces.iter().chain(&self.superclass)
    }

    pub fn own_method(self: &Rc<Self>, name: &str, descriptor: &str) -> Option<Method> {
        let file = self.file.clone()?;
        let index = file.methods.iter().position(|m| m.name == name && m.descriptor == descriptor)?;
        Some(Method { class: self.clone(), file, index })
    }

    /// In the superclasses first, then default methods of interfaces, then abstract ones.
    pub fn find_method(self: &Rc<Self>, name: &str, descriptor: &str) -> Option<Method> {
        let mut next = Some(self);
        let mut declared = None;
        while let Some(class) = next {
            if let Some(method) = class.own_method(name, descriptor) {
                if !method.has(ACC_ABSTRACT) {
                    return Some(method);
                }
                declared.get_or_insert(method);
            }
            next = class.superclass.as_ref();
        }
        let mut inherited = Vec::new();
        self.collect_interface_methods(name, descriptor, &mut inherited);
        let is_overridden = |method: &Method| {
            let class = &method.class.name;
            inherited.iter().any(|o| o.class.name != *class && o.class.is_subtype(class))
        };
        let most_specific =
            inherited.iter().find(|method| !method.has(ACC_ABSTRACT) && !is_overridden(method));
        most_specific.cloned().or(declared).or_else(|| inherited.into_iter().next())
    }

    fn collect_interface_methods(
        self: &Rc<Self>,
        name: &str,
        descriptor: &str,
        found: &mut Vec<Method>,
    ) {
        if self.is_interface() {
            found.extend(self.own_method(name, descriptor));
        }
        for supertype in self.supertypes() {
            supertype.collect_interface_methods(name, descriptor, found);
        }
    }

    /// Whether values of this class can be assigned to the type.
    pub fn is_subtype(&self, name: &str) -> bool {
        if self.name == name || self.supertypes().any(|supertype| supertype.is_subtype(name)) {
            return true;
        }
        self.name.starts_with('[') && matches!(name, "java/lang/Cloneable" | "java/io/Serializable")
    }
}

/// The class of the elements of an array, or the letter of their primitive type.
pub fn component(array: &str) -> &str {
    let descriptor = array.strip_prefix('[').unwrap_or(array);
    descriptor.strip_prefix('L').and_then(|name| name.strip_suffix(';')).unwrap_or(descriptor)
}

/// The name of the class of arrays with such elements.
pub fn array_of(class: &str) -> String {
    if class.starts_with('[') { format!("[{class}") } else { format!("[L{class};") }
}
