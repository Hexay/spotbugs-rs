//! Types with parameters, type variables and wildcards, as in `GenericObjectType`.

use std::fmt;
use std::rc::Rc;

use super::Type;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wildcard {
    Extends,
    Super,
}

#[derive(Debug)]
pub struct Generic {
    /// Dotted; `java.lang.Object` for variables and wildcards.
    pub class_name: Rc<str>,
    pub kind: GenericKind,
}

#[derive(Debug)]
pub enum GenericKind {
    Parameterized(Vec<Type>),
    /// The name of a type variable, or `*`.
    Variable(String),
    Bounded(Wildcard, Type),
}

/// `TypeCategory`
pub enum Category<'t> {
    Plain,
    Array,
    Parameterized,
    Variable,
    Wildcard,
    Bounded(&'t Type),
}

impl Type {
    /// `None` if this is not a reference type, which the original does not expect.
    pub fn category(&self) -> Option<Category<'_>> {
        Some(match self {
            Self::Generic(generic) => match &generic.kind {
                GenericKind::Parameterized(_) => Category::Parameterized,
                GenericKind::Variable(name) if name == "*" => Category::Wildcard,
                GenericKind::Variable(_) => Category::Variable,
                GenericKind::Bounded(_, bound) => Category::Bounded(bound),
            },
            Self::Array(..) => Category::Array,
            _ if self.is_reference() => Category::Plain,
            _ => return None,
        })
    }

    /// `getUpperBound`
    pub fn upper_bound(&self) -> &Self {
        match self {
            Self::Generic(generic) => match &generic.kind {
                GenericKind::Bounded(Wildcard::Extends, bound) => bound,
                _ => self,
            },
            _ => self,
        }
    }

    /// `parameters` must not be empty.
    pub fn parameterized(class_name: &str, parameters: Vec<Self>) -> Self {
        Self::generic(class_name, GenericKind::Parameterized(parameters))
    }

    pub(super) fn generic(class_name: &str, kind: GenericKind) -> Self {
        Self::Generic(Rc::new(Generic { class_name: class_name.replace('/', ".").into(), kind }))
    }

    pub fn parameters(&self) -> Option<&[Self]> {
        match self {
            Self::Generic(generic) => generic.parameters(),
            _ => None,
        }
    }

    /// `GenericUtilities.merge`: a plain object type gets the parameters of `known`, and null all
    /// of it.
    pub fn with_parameters_of(self, known: Option<&Self>) -> Self {
        let Some(Self::Generic(known_generic)) = known else { return self };
        match (&self, known_generic.parameters()) {
            (Self::Null, _) => Self::Generic(known_generic.clone()),
            (Self::Object(name) | Self::Traced(name, _), Some(parameters)) => {
                Self::parameterized(name, parameters.to_vec())
            }
            // The original loses the set of exceptions here.
            (Self::Exception(exception), Some(parameters)) => {
                Self::parameterized(&exception.class_name, parameters.to_vec())
            }
            _ => self,
        }
    }
}

impl Generic {
    pub fn parameters(&self) -> Option<&[Type]> {
        match &self.kind {
            GenericKind::Parameterized(parameters) => Some(parameters),
            _ => None,
        }
    }

    /// `GenericObjectType.produce`: the type of a value that is declared as this one.
    pub fn produce(this: &Rc<Self>) -> Type {
        match &this.kind {
            GenericKind::Parameterized(_) => Type::Generic(this.clone()),
            GenericKind::Bounded(Wildcard::Extends, bound) => bound.clone(),
            GenericKind::Bounded(Wildcard::Super, _) | GenericKind::Variable(_) => Type::object(),
        }
    }

    pub fn java_equals(&self, other: &Self) -> bool {
        self.class_name == other.class_name
            && match (&self.kind, &other.kind) {
                (GenericKind::Parameterized(a), GenericKind::Parameterized(b)) => {
                    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.java_equals(b))
                }
                (GenericKind::Variable(a), GenericKind::Variable(b)) => a == b,
                (GenericKind::Bounded(a, x), GenericKind::Bounded(b, y)) => {
                    a == b && x.java_equals(y)
                }
                _ => false,
            }
    }
}

impl fmt::Display for Generic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.kind {
            GenericKind::Parameterized(parameters) => {
                write!(f, "{}<", self.class_name)?;
                for (i, parameter) in parameters.iter().enumerate() {
                    write!(f, "{}{parameter}", if i == 0 { "" } else { "," })?;
                }
                f.write_str(">")
            }
            GenericKind::Variable(name) if name == "*" => f.write_str("?"),
            GenericKind::Variable(name) => f.write_str(name),
            GenericKind::Bounded(Wildcard::Extends, bound) => write!(f, "? extends {bound}"),
            GenericKind::Bounded(Wildcard::Super, bound) => write!(f, "? super {bound}"),
        }
    }
}
