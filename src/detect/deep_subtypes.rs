//! Port of `DeepSubtypeAnalysis` and `Analyze.deepInstanceOf`: how likely the objects of a type are
//! serializable or remote.

use crate::analysis::{Classes, MissingClass, Subtypes};
use crate::classfile::ClassFile;
use crate::types::Type;

use super::context::{Shared, ACC_ABSTRACT, ACC_FINAL, ACC_INTERFACE};

type Lookup<T> = Result<T, MissingClass>;

const SERIALIZABLE: &str = "java/io/Serializable";

pub struct DeepSubtypes<'a> {
    classes: &'a Classes<'a>,
    subtypes: &'a Subtypes,
}

impl<'a> DeepSubtypes<'a> {
    pub fn new(shared: &'a Shared) -> Self {
        Self { classes: &shared.classes, subtypes: &shared.subtypes }
    }

    /// `isDeepSerializable(ReferenceType)`
    pub fn is_serializable(&self, kind: &Type) -> Lookup<f64> {
        let kind = element_type(kind);
        if matches!(kind, Type::Primitive(_)) {
            return Ok(1.0);
        }
        let mut result = self.is_descriptor_serializable(&kind.descriptor())?;
        for parameter in self.container_parameters(kind)? {
            result = result.min(self.is_serializable(parameter)?);
        }
        Ok(result)
    }

    pub fn least_serializable_component(&self, kind: &Type) -> Lookup<Type> {
        let element = element_type(kind);
        if matches!(element, Type::Primitive(_)) {
            return Ok(kind.clone());
        }
        let mut result = element.clone();
        let mut value = self.is_descriptor_serializable(&element.descriptor())?;
        for parameter in self.container_parameters(element)? {
            let of_parameter = self.is_serializable(parameter)?;
            if value > of_parameter {
                value = of_parameter;
                result = self.least_serializable_component(parameter)?;
            }
        }
        Ok(result)
    }

    /// `isDeepRemote`
    pub fn is_remote(&self, kind: &Type) -> f64 {
        const UNKNOWN: f64 = 0.99;
        let name = element_type(kind).descriptor();
        let name = name.strip_prefix('L').and_then(|name| name.strip_suffix(';'));
        match name.map(|name| (name, self.classes.java_class(name))) {
            Some(("java/lang/Object", _)) => UNKNOWN,
            Some((_, Ok(class))) => self.is_instance(&class, "java/rmi/Remote").unwrap_or(UNKNOWN),
            _ => UNKNOWN,
        }
    }

    /// The type parameters of collections and maps.
    fn container_parameters<'t>(&self, kind: &'t Type) -> Lookup<&'t [Type]> {
        if !matches!(kind, Type::Generic(_)) {
            return Ok(&[]);
        }
        let is_a = |name| self.classes.is_subtype_of(kind, &Type::of_class(name));
        let is_container = is_a("java.util.Collection")? || is_a("java.util.Map")?;
        Ok(kind.parameters().filter(|_| is_container).unwrap_or_default())
    }

    fn is_descriptor_serializable(&self, descriptor: &str) -> Lookup<f64> {
        let Some(name) = descriptor.strip_prefix('L') else { return Ok(1.0) };
        let name = name.trim_end_matches(';');
        if name == "java/lang/Object" {
            return Ok(0.99);
        }
        self.is_class_serializable(&*self.classes.java_class(name)?)
    }

    /// `isDeepSerializable(JavaClass)`
    pub fn is_class_serializable(&self, class: &ClassFile) -> Lookup<f64> {
        const SURE: f64 = 0.9;
        if class.name == "java/lang/Object" {
            return Ok(0.4);
        }
        let mut result = self.is_instance(class, SERIALIZABLE)?;
        if result >= SURE || class.access & ACC_FINAL != 0 {
            return Ok(result);
        }
        let collection = self.is_instance(class, "java/util/Collection")?;
        let map = self.is_instance(class, "java/util/Map")?;
        let is_abstract = class.access & (ACC_INTERFACE | ACC_ABSTRACT) != 0;
        if is_abstract {
            result = result.max(map.max(collection) * 0.95);
            if result >= SURE {
                return Ok(result);
            }
        }
        let subtypes = self.subtypes.direct(self.classes, &class.name);
        let confidence = match (is_abstract, subtypes.iter().any(|name| *name != class.name)) {
            (true, _) => 0.8,
            (false, true) => 0.6,
            (false, false) => 0.2,
        };
        if is_abstract {
            result = result.max(0.4);
        }
        let halfway = (1.0 + confidence) / 2.0;
        result = result.max(halfway * collection);
        if result >= SURE {
            return Ok(result);
        }
        result = result.max(halfway * map);
        if result >= SURE {
            return Ok(result);
        }
        result = result.max(halfway * 0.5 * self.is_instance(class, "java/util/Comparator")?);
        for name in subtypes.iter().filter(|name| **name != class.name) {
            if result >= SURE {
                break;
            }
            let subtype = self.classes.java_class(name)?;
            result = result.max(confidence * self.is_instance(&subtype, SERIALIZABLE)?);
        }
        Ok(result)
    }

    /// `Analyze.deepInstanceOf`: how likely an object of type `x` is a `y`.
    pub fn is_instance(&self, x: &ClassFile, y: &str) -> Lookup<f64> {
        let classes = self.classes;
        let y = classes.get(y)?;
        if x.name == y.name || classes.is_instance(&x.name, &y.name)? {
            return Ok(1.0);
        }
        if !classes.is_instance(&y.name, &x.name)? {
            let has = |flag: u16| [x, &*y].iter().any(|class| class.access & flag != 0);
            if has(ACC_FINAL) || !has(ACC_INTERFACE) {
                return Ok(0.0);
            }
        }
        let of_x = self.subtypes.all_in_order(classes, &x.name);
        let of_y = self.subtypes.all(classes, &y.name);
        let is_concrete = |name: &String| {
            let class = classes.get(name);
            class.is_ok_and(|class| class.access & (ACC_ABSTRACT | ACC_INTERFACE) == 0)
        };
        if of_x.iter().any(|name| of_y.contains(name)) {
            let has_others = of_x.iter().any(|name| !of_y.contains(name) && is_concrete(name));
            return Ok(if has_others { 0.7 } else { 0.99 });
        }
        if !of_x.iter().any(is_concrete) {
            return Ok(0.3);
        }
        Ok(if x.access & (ACC_ABSTRACT | ACC_INTERFACE) != 0 { 0.2 } else { 0.1 })
    }
}

fn element_type(kind: &Type) -> &Type {
    match kind {
        Type::Array(element, _) => element,
        kind => kind,
    }
}
