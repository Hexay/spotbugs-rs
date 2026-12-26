//! Where a value comes from, as far as that tells how safe `==` is: the types of
//! `FindRefComparison`.

use super::Type;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    DynamicString,
    StaticString,
    EmptyString,
    ParameterString,
    /// A final field, by its number in the analysis.
    Constant(usize),
}

impl Type {
    pub fn origin(&self) -> Option<Origin> {
        match self {
            Self::Traced(_, origin) => Some(*origin),
            _ => None,
        }
    }

    /// The empty string is one of the static strings.
    pub fn is_static_string(&self) -> bool {
        matches!(self.origin(), Some(Origin::StaticString | Origin::EmptyString))
    }

    pub fn is_parameter_string(&self) -> bool {
        self.origin() == Some(Origin::ParameterString)
    }

    /// For merging, where strings of different origins are just strings.
    pub fn without_string_origin(&self) -> Self {
        match self {
            Self::Traced(_, Origin::Constant(_)) => self.clone(),
            Self::Traced(name, _) => Self::Object(name.clone()),
            _ => self.clone(),
        }
    }
}
