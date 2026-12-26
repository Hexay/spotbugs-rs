//! What the interpreted program works with.

use std::cell::RefCell;
use std::rc::Rc;

use super::classes::Class;
use super::stop::{Run, Stop};
use crate::classfile::annotations::ElementValue;
use crate::java::regex;

#[derive(Clone)]
pub enum Value {
    /// Also the types that are smaller than `int`.
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    Null,
    Ref(Rc<Object>),
}

pub struct Object {
    pub class: Rc<Class>,
    /// The identity hash code.
    pub hash: i32,
    /// By `Class::slot_of`.
    pub fields: RefCell<Vec<Value>>,
    pub payload: Payload,
}

/// What an object has besides its fields.
pub enum Payload {
    None,
    Array(RefCell<Vec<Value>>),
    /// Of a `Class`: a slashed name, an array descriptor or the name of a primitive type.
    Mirror(String),
    /// Of a `Throwable`: the stack trace.
    Trace(RefCell<Vec<String>>),
    /// Of a `Pattern`.
    Compiled(RefCell<Option<Rc<regex::Pattern>>>),
    /// An annotation of the class with this name, and its `value`.
    Proxy { class: String, value: Option<ElementValue> },
    Lambda(Lambda),
    /// What `toString` returns.
    Opaque(String),
}

pub struct Lambda {
    /// The name of the only method of the interface.
    pub method: String,
    pub implementation: Handle,
    pub captured: Vec<Value>,
}

/// A method handle.
#[derive(Clone)]
pub struct Handle {
    pub kind: u8,
    pub class: String,
    pub name: String,
    pub descriptor: String,
}

fn wrong_type<T>() -> Run<T> {
    Err(Stop::unsupported("a value of an unexpected type"))
}

impl Value {
    /// `value` of a field that was never set.
    pub fn default_of(descriptor: &str) -> Self {
        match descriptor.as_bytes().first() {
            Some(b'J') => Self::Long(0),
            Some(b'F') => Self::Float(0.0),
            Some(b'D') => Self::Double(0.0),
            Some(b'L' | b'[') => Self::Null,
            _ => Self::Int(0),
        }
    }

    pub fn boolean(value: bool) -> Self {
        Self::Int(value.into())
    }

    pub fn is_wide(&self) -> bool {
        matches!(self, Self::Long(_) | Self::Double(_))
    }

    pub fn int(&self) -> Run<i32> {
        if let Self::Int(value) = self { Ok(*value) } else { wrong_type() }
    }

    pub fn long(&self) -> Run<i64> {
        if let Self::Long(value) = self { Ok(*value) } else { wrong_type() }
    }

    pub fn float(&self) -> Run<f32> {
        if let Self::Float(value) = self { Ok(*value) } else { wrong_type() }
    }

    pub fn double(&self) -> Run<f64> {
        if let Self::Double(value) = self { Ok(*value) } else { wrong_type() }
    }

    /// Nothing for null.
    pub fn reference(&self) -> Run<Option<&Rc<Object>>> {
        match self {
            Self::Ref(object) => Ok(Some(object)),
            Self::Null => Ok(None),
            _ => wrong_type(),
        }
    }

    /// Throws a `NullPointerException` for null.
    pub fn object(&self) -> Run<&Rc<Object>> {
        self.reference()?.ok_or_else(Stop::null_pointer)
    }

    pub fn is_same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Ref(a), Self::Ref(b)) => Rc::ptr_eq(a, b),
            (Self::Null, Self::Null) => true,
            _ => false,
        }
    }
}

impl Object {
    pub fn field(&self, class: &str, name: &str) -> Run<Value> {
        let slot = self.class.slot_of(class, name)?;
        Ok(self.fields.borrow()[slot].clone())
    }

    pub fn set_field(&self, class: &str, name: &str, value: Value) -> Run<()> {
        let slot = self.class.slot_of(class, name)?;
        self.fields.borrow_mut()[slot] = value;
        Ok(())
    }

    pub fn elements(&self) -> Run<&RefCell<Vec<Value>>> {
        match &self.payload {
            Payload::Array(elements) => Ok(elements),
            _ => Err(Stop::unsupported("an array is expected")),
        }
    }
}
