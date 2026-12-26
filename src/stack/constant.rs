//! The boxed Java constants that `OpcodeStack.Item` tracks.

use std::fmt;
use std::rc::Rc;

use crate::java::{double_to_string, float_to_string};

#[derive(Debug, Clone)]
pub enum Constant {
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    Byte(i8),
    Short(i16),
    Char(u16),
    Boolean(bool),
    String(Rc<str>),
}

/// The original throws `IllegalArgumentException` or `ClassCastException`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WrongConstant;

/// `Object.equals` of the boxes: different types differ, NaN equals itself, 0.0 is not -0.0.
impl PartialEq for Constant {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Int(a), Self::Int(b)) => a == b,
            (Self::Long(a), Self::Long(b)) => a == b,
            (Self::Float(a), Self::Float(b)) => a.to_bits() == b.to_bits() || a.is_nan() && b.is_nan(),
            (Self::Double(a), Self::Double(b)) => {
                a.to_bits() == b.to_bits() || a.is_nan() && b.is_nan()
            }
            (Self::Byte(a), Self::Byte(b)) => a == b,
            (Self::Short(a), Self::Short(b)) => a == b,
            (Self::Char(a), Self::Char(b)) => a == b,
            (Self::Boolean(a), Self::Boolean(b)) => a == b,
            (Self::String(a), Self::String(b)) => a == b,
            _ => false,
        }
    }
}

/// `Object.toString`
impl fmt::Display for Constant {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Int(v) => v.fmt(f),
            Self::Long(v) => v.fmt(f),
            Self::Float(v) => f.write_str(&float_to_string(*v)),
            Self::Double(v) => f.write_str(&double_to_string(*v)),
            Self::Byte(v) => v.fmt(f),
            Self::Short(v) => v.fmt(f),
            Self::Char(v) => f.write_str(&String::from_utf16_lossy(&[*v])),
            Self::Boolean(v) => v.fmt(f),
            Self::String(v) => f.write_str(v),
        }
    }
}

impl Constant {
    pub fn string(text: &str) -> Self {
        Self::String(text.into())
    }

    /// `java.lang.Number`, which characters and booleans are not.
    pub fn is_number(&self) -> bool {
        !matches!(self, Self::Char(_) | Self::Boolean(_) | Self::String(_))
    }

    /// `Number.intValue`. Rust's `as` saturates floating point like Java's casts.
    pub fn number_as_int(&self) -> Option<i32> {
        Some(match *self {
            Self::Int(v) => v,
            Self::Long(v) => v as i32,
            Self::Float(v) => v as i32,
            Self::Double(v) => v as i32,
            Self::Byte(v) => v.into(),
            Self::Short(v) => v.into(),
            _ => return None,
        })
    }

    pub fn number_as_long(&self) -> Option<i64> {
        Some(match *self {
            Self::Int(v) => v.into(),
            Self::Long(v) => v,
            Self::Float(v) => v as i64,
            Self::Double(v) => v as i64,
            Self::Byte(v) => v.into(),
            Self::Short(v) => v.into(),
            _ => return None,
        })
    }

    pub fn number_as_float(&self) -> Option<f32> {
        Some(match *self {
            Self::Int(v) => v as f32,
            Self::Long(v) => v as f32,
            Self::Float(v) => v,
            Self::Double(v) => v as f32,
            Self::Byte(v) => v.into(),
            Self::Short(v) => v.into(),
            _ => return None,
        })
    }

    pub fn number_as_double(&self) -> Option<f64> {
        Some(match *self {
            Self::Int(v) => v.into(),
            Self::Long(v) => v as f64,
            Self::Float(v) => v.into(),
            Self::Double(v) => v,
            Self::Byte(v) => v.into(),
            Self::Short(v) => v.into(),
            _ => return None,
        })
    }

    /// `constantToInt`; the only conversion that accepts booleans.
    pub fn to_int(&self) -> Result<i32, WrongConstant> {
        match *self {
            Self::Char(v) => Ok(v.into()),
            Self::Boolean(v) => Ok(v.into()),
            _ => self.number_as_int().ok_or(WrongConstant),
        }
    }

    pub fn to_long(&self) -> Result<i64, WrongConstant> {
        match *self {
            Self::Char(v) => Ok(v.into()),
            _ => self.number_as_long().ok_or(WrongConstant),
        }
    }

    pub fn to_float(&self) -> Result<f32, WrongConstant> {
        match *self {
            Self::Char(v) => Ok(v.into()),
            _ => self.number_as_float().ok_or(WrongConstant),
        }
    }

    pub fn to_double(&self) -> Result<f64, WrongConstant> {
        match *self {
            Self::Char(v) => Ok(v.into()),
            _ => self.number_as_double().ok_or(WrongConstant),
        }
    }

    /// The constant after a cast to the type with this signature, boxed or not.
    pub fn cast(self, signature: &str) -> Self {
        let Some(int) = self.number_as_int() else { return self };
        match signature {
            "Z" | "Ljava/lang/Boolean;" => Self::Boolean(int != 0),
            "B" | "Ljava/lang/Byte;" => Self::Byte(int as i8),
            "S" | "Ljava/lang/Short;" => Self::Short(int as i16),
            "C" | "Ljava/lang/Character;" => Self::Char(int as u16),
            "I" | "Ljava/lang/Integer;" => Self::Int(int),
            "J" | "Ljava/lang/Long;" => self.number_as_long().map_or(self, Self::Long),
            "F" | "Ljava/lang/Float;" => self.number_as_float().map_or(self, Self::Float),
            "D" | "Ljava/lang/Double;" => self.number_as_double().map_or(self, Self::Double),
            _ => self,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Constant::{self, *};

    #[test]
    fn equality_is_that_of_java_boxes() {
        assert_ne!(Int(1), Long(1));
        assert_eq!(Double(f64::NAN), Double(f64::NAN));
        assert_ne!(Float(0.0), Float(-0.0));
    }

    #[test]
    fn casts_narrow_like_java() {
        assert_eq!(Int(200).cast("B"), Byte(-56));
        assert_eq!(Double(1e20).cast("I"), Int(i32::MAX));
        assert_eq!(Int(-1).cast("C"), Char(65535));
        assert_eq!(Constant::string("x").cast("I"), Constant::string("x"));
    }
}
