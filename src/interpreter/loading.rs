//! Finds classes like `ValidatorClassLoader`, and initializes them.

use std::rc::Rc;

use super::classes::{component, is_annotation_class, Class, Progress, ACC_STATIC, OBJECT};
use super::stop::{Run, Stop};
use super::value::{Object, Value};
use super::Machine;
use crate::classfile::{Attribute, ClassFile, Constant};

impl Machine<'_, '_> {
    /// `ValidatorClassLoader.loadClass`: the JDK, then SpotBugs for annotations, then the
    /// analyzed program.
    // TODO: classes of the program in the packages of the JDK do not win in the original.
    pub fn load(&mut self, name: &str) -> Run<Rc<Class>> {
        if let Some(class) = self.state.loaded.get(name) {
            return Ok(class.clone());
        }
        let class = if name.starts_with('[') {
            if name.ends_with(';') {
                self.load(component(name))?;
            }
            Class::new(name, Some(self.load(OBJECT)?), Vec::new())
        } else {
            let file = if is_annotation_class(name) {
                self.state.annotations.class(name)
            } else {
                self.classes.get(name).ok()
            };
            let file = file.ok_or_else(|| Stop::Linkage {
                class: "NoClassDefFoundError",
                message: Some(name.to_owned()),
            })?;
            self.prepare(file)?
        };
        let class = Rc::new(class);
        self.state.loaded.insert(name.to_owned(), class.clone());
        self.set_constants(&class)?;
        Ok(class)
    }

    fn prepare(&mut self, file: Rc<ClassFile>) -> Run<Class> {
        let superclass = file.superclass.as_deref().map(|name| self.load(name)).transpose()?;
        let interfaces = self.load_all(file.interfaces.iter().map(String::as_str))?;
        let mut class = Class::new(&file.name, superclass, interfaces);
        class.add_fields(&file);
        class.progress.set(Progress::Loaded);
        class.file = Some(file);
        Ok(class)
    }

    fn load_all<'n>(&mut self, names: impl Iterator<Item = &'n str>) -> Run<Vec<Rc<Class>>> {
        names.map(|name| self.load(name)).collect()
    }

    /// Static fields with a `ConstantValue`.
    fn set_constants(&mut self, class: &Rc<Class>) -> Run<()> {
        let Some(file) = &class.file else { return Ok(()) };
        let fields = file.fields.iter().filter(|field| field.access & ACC_STATIC != 0);
        for (slot, field) in fields.enumerate() {
            let constant = field.attributes.iter().find_map(|attribute| match attribute {
                Attribute::ConstantValue(index) => Some(*index),
                _ => None,
            });
            if let Some(index) = constant {
                let value = match file.constants.get(index)? {
                    Constant::Integer(value) => Value::Int(*value),
                    Constant::Long(value) => Value::Long(*value),
                    Constant::Float(value) => Value::Float(*value),
                    Constant::Double(value) => Value::Double(*value),
                    Constant::String(text) => self.literal(file.constants.utf8(*text)?)?,
                    _ => continue,
                };
                class.statics.borrow_mut()[slot] = value;
            }
        }
        Ok(())
    }

    /// Runs `<clinit>` of a class and its superclasses.
    pub fn initialize(&mut self, class: &Rc<Class>) -> Run<()> {
        self.check_supported(class)?;
        match class.progress.get() {
            Progress::Initialized => return Ok(()),
            Progress::Failed => {
                let message = format!("Could not initialize class {}", class.name.replace('/', "."));
                return Err(Stop::Linkage { class: "NoClassDefFoundError", message: Some(message) });
            }
            Progress::Loaded => class.progress.set(Progress::Initialized),
        }
        let result = match &class.superclass {
            Some(superclass) if !class.is_interface() => self.initialize(superclass),
            _ => Ok(()),
        };
        let result = result.and_then(|()| match class.own_method("<clinit>", "()V") {
            Some(method) => self.invoke(&method, Vec::new()).map(|_| ()),
            None => Ok(()),
        });
        result.map_err(|stop| {
            class.progress.set(Progress::Failed);
            match stop {
                Stop::Thrown(e) if !e.class.is_subtype("java/lang/Error") => {
                    Stop::Linkage { class: "ExceptionInInitializerError", message: None }
                }
                stop => stop,
            }
        })
    }

    /// A class without a class file.
    pub fn made_up(&mut self, name: &str, interfaces: &[&str]) -> Run<Rc<Class>> {
        let superclass = self.load(OBJECT)?;
        let interfaces = self.load_all(interfaces.iter().copied())?;
        Ok(Rc::new(Class::new(name, Some(superclass), interfaces)))
    }

    pub fn is_instance(&self, object: &Object, name: &str) -> bool {
        self.is_assignable(&object.class, name)
    }

    /// Arrays can be assigned to arrays if their elements can.
    fn is_assignable(&self, class: &Class, name: &str) -> bool {
        if class.is_subtype(name) {
            return true;
        }
        let has_references = class.name.starts_with("[[") || class.name.starts_with("[L");
        if !has_references || !name.starts_with('[') {
            return false;
        }
        let (from, to) = (component(&class.name), component(name));
        let from = || self.state.loaded.get(from);
        to == OBJECT || from().is_some_and(|from| self.is_assignable(from, to))
    }
}
