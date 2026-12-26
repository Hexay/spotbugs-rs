//! The types that the dataflow analyses give to values: those of BCEL and of `ba/type`.

mod exceptions;
mod generics;
mod origin;
mod signatures;

use std::fmt;
use std::rc::Rc;

pub use exceptions::{ExceptionSet, ExceptionType, ExceptionTypes};
pub use generics::{Category, Generic, Wildcard};
pub use origin::Origin;
pub use signatures::{generic_parameters, SignatureError};

pub const OBJECT: &str = "java.lang.Object";
pub const THROWABLE: &str = "java.lang.Throwable";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Primitive {
    Boolean,
    Char,
    Float,
    Double,
    Byte,
    Short,
    Int,
    Long,
}

/// There is no `PartialEq` because equality in the original is not symmetric: see `java_equals`.
#[derive(Debug, Clone)]
pub enum Type {
    Void,
    Primitive(Primitive),
    /// Dotted
    Object(Rc<str>),
    /// An object type, dotted, whose origin is known. Only equals itself.
    Traced(Rc<str>, Origin),
    Generic(Rc<Generic>),
    /// What a handler catches, as far as it is known.
    Exception(Rc<ExceptionType>),
    /// The element type is not an array itself.
    Array(Rc<Type>, usize),
    Null,
    ReturnAddress,
    Top,
    Bottom,
    /// The other word of a `long` or a `double`.
    LongExtra,
    DoubleExtra,
}

impl Primitive {
    pub fn name(self) -> &'static str {
        match self {
            Self::Boolean => "boolean",
            Self::Char => "char",
            Self::Float => "float",
            Self::Double => "double",
            Self::Byte => "byte",
            Self::Short => "short",
            Self::Int => "int",
            Self::Long => "long",
        }
    }

    pub fn descriptor(self) -> char {
        match self {
            Self::Boolean => 'Z',
            Self::Char => 'C',
            Self::Float => 'F',
            Self::Double => 'D',
            Self::Byte => 'B',
            Self::Short => 'S',
            Self::Int => 'I',
            Self::Long => 'J',
        }
    }

    pub fn from_descriptor(descriptor: char) -> Option<Self> {
        Some(match descriptor {
            'Z' => Self::Boolean,
            'C' => Self::Char,
            'F' => Self::Float,
            'D' => Self::Double,
            'B' => Self::Byte,
            'S' => Self::Short,
            'I' => Self::Int,
            'J' => Self::Long,
            _ => return None,
        })
    }

    /// The operand of `newarray`.
    pub fn from_array_code(code: u8) -> Option<Self> {
        "ZCFDBSIJ".chars().nth(usize::from(code.checked_sub(4)?)).and_then(Self::from_descriptor)
    }

    /// Everything that is an `int` on the operand stack.
    pub fn is_integer(self) -> bool {
        !matches!(self, Self::Float | Self::Double | Self::Long)
    }
}

impl Type {
    pub const INT: Self = Self::Primitive(Primitive::Int);
    pub const LONG: Self = Self::Primitive(Primitive::Long);
    pub const FLOAT: Self = Self::Primitive(Primitive::Float);
    pub const DOUBLE: Self = Self::Primitive(Primitive::Double);

    pub fn object() -> Self {
        Self::Object(OBJECT.into())
    }

    pub fn throwable() -> Self {
        Self::Object(THROWABLE.into())
    }

    /// `name` is slashed or dotted.
    pub fn of_class(name: &str) -> Self {
        Self::Object(name.replace('/', ".").into())
    }

    /// From what a class constant holds: a slashed name or an array descriptor.
    pub fn of_constant(name: &str) -> Self {
        if name.starts_with('[') { Self::from_descriptor(name) } else { Self::of_class(name) }
    }

    /// Without type parameters. An invalid descriptor gives `Bottom`.
    pub fn from_descriptor(descriptor: &str) -> Self {
        let element = descriptor.trim_start_matches('[');
        let kind = match element.chars().next() {
            Some('L') => Self::of_class(element[1..].trim_end_matches(';')),
            Some('V') => Self::Void,
            Some(c) => Primitive::from_descriptor(c).map_or(Self::Bottom, Self::Primitive),
            None => Self::Bottom,
        };
        match descriptor.len() - element.len() {
            0 => kind,
            dimensions => Self::array_of(kind, dimensions),
        }
    }

    pub fn array_of(element: Self, dimensions: usize) -> Self {
        match element {
            Self::Array(element, more) => Self::Array(element, dimensions + more),
            element => Self::Array(Rc::new(element), dimensions),
        }
    }

    /// The type of the elements of an array.
    pub fn element(&self) -> Option<Self> {
        match self {
            Self::Array(element, 1) => Some((**element).clone()),
            Self::Array(element, dimensions) => Some(Self::Array(element.clone(), dimensions - 1)),
            _ => None,
        }
    }

    /// The dotted class name of an object type, which arrays and null are not.
    pub fn class_name(&self) -> Option<&Rc<str>> {
        match self {
            Self::Object(name) | Self::Traced(name, _) => Some(name),
            Self::Generic(generic) => Some(&generic.class_name),
            Self::Exception(exception) => Some(&exception.class_name),
            _ => None,
        }
    }

    pub fn is_object(&self) -> bool {
        self.class_name().is_some()
    }

    pub fn is_reference(&self) -> bool {
        self.is_object() || matches!(self, Self::Array(..) | Self::Null)
    }

    pub fn is_throwable(&self) -> bool {
        matches!(self, Self::Object(name) if &**name == THROWABLE)
    }

    /// Without type parameters, like `Type.getSignature`.
    pub fn descriptor(&self) -> String {
        match self {
            Self::Void => "V".to_owned(),
            Self::Primitive(primitive) => primitive.descriptor().to_string(),
            Self::Array(element, dimensions) => "[".repeat(*dimensions) + &element.descriptor(),
            _ => match self.class_name() {
                Some(name) => format!("L{};", name.replace('.', "/")),
                None => self.to_string(),
            },
        }
    }

    /// `this.equals(other)`. A plain object type equals the generic and exception types of the same
    /// class, but not the other way round.
    pub fn java_equals(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Object(name), _) => other.class_name() == Some(name),
            (Self::Traced(a, x), Self::Traced(b, y)) => a == b && x == y,
            (Self::Generic(a), Self::Generic(b)) => a.java_equals(b),
            (Self::Exception(a), Self::Exception(b)) => a.java_equals(b),
            (Self::Array(a, m), Self::Array(b, n)) => m == n && a.java_equals(b),
            (Self::Primitive(a), Self::Primitive(b)) => a == b,
            (Self::Void, Self::Void)
            | (Self::Null, Self::Null)
            | (Self::ReturnAddress, Self::ReturnAddress)
            | (Self::Top, Self::Top)
            | (Self::Bottom, Self::Bottom)
            | (Self::LongExtra, Self::LongExtra)
            | (Self::DoubleExtra, Self::DoubleExtra) => true,
            _ => false,
        }
    }
}

/// `GenericUtilities.getString`; differs from `Type.toString` only for arrays of generic types.
impl fmt::Display for Type {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Void => f.write_str("void"),
            Self::Primitive(primitive) => f.write_str(primitive.name()),
            Self::Object(name) | Self::Traced(name, _) => f.write_str(name),
            Self::Generic(generic) => generic.fmt(f),
            Self::Exception(exception) => exception.fmt(f),
            Self::Array(element, dimensions) => write!(f, "{element}{}", "[]".repeat(*dimensions)),
            Self::Null => f.write_str("<null type>"),
            Self::ReturnAddress => f.write_str("<return address>"),
            Self::Top => f.write_str("<top>"),
            Self::Bottom => f.write_str("<bottom>"),
            Self::LongExtra => f.write_str("<long extra>"),
            Self::DoubleExtra => f.write_str("<double extra>"),
        }
    }
}

impl Type {
    /// `Type.toString`, which does not know the type parameters of the elements of an array.
    pub fn to_java_string(&self) -> String {
        match self {
            Self::Array(element, dimensions) => match element.class_name() {
                Some(name) => format!("{name}{}", "[]".repeat(*dimensions)),
                None => self.to_string(),
            },
            _ => self.to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn equality_is_not_symmetric() {
        let plain = Type::of_class("java/util/List");
        let generic = Type::from_generic("Ljava/util/List<Ljava/lang/String;>;").unwrap().unwrap();
        assert!(plain.java_equals(&generic));
        assert!(!generic.java_equals(&plain));
        assert!(generic.java_equals(&generic.clone()));
    }

    #[test]
    fn describes_arrays() {
        let array = Type::from_descriptor("[[Ljava/lang/String;");
        assert_eq!(array.to_string(), "java.lang.String[][]");
        assert_eq!(array.descriptor(), "[[Ljava/lang/String;");
        assert_eq!(array.element().unwrap().to_string(), "java.lang.String[]");
        assert_eq!(Primitive::from_array_code(10), Some(Primitive::Int));
    }
}
