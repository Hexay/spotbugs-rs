//! Port of `OpcodeStack.Item`: what is known about one value on the operand stack.

use std::cell::RefCell;
use std::rc::Rc;

use super::constant::Constant;
use super::injection::{self, HttpParameterInjection};
use super::kind::SpecialKind;
use crate::analysis::MemberId;

/// Items are shared between slots, and a change to one shows in all of them, as in the original.
pub type ItemRef = Rc<RefCell<Item>>;

/// A stack or the local variables, some of which may be unset.
pub type Items = Vec<Option<ItemRef>>;

/// Where a value was loaded from or returned by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    Field(Rc<MemberId>),
    Method(Rc<MemberId>),
}

#[derive(Debug, Clone)]
pub struct Item {
    pub special_kind: SpecialKind,
    pub signature: Rc<str>,
    pub constant: Option<Constant>,
    pub source: Option<Source>,
    pub pc: i32,
    pub register: i32,
    pub field_loaded_from_register: i32,
    pub injection: Option<Rc<HttpParameterInjection>>,
    /// Only for detectors with a stack of `StackScan::with_user_values`.
    pub user_value: Option<bool>,
    pub is_initial_parameter: bool,
    pub is_null: bool,
    /// Use `could_be_zero`, which also looks at the constant.
    could_be_zero_flag: bool,
}

/// `Item.equals`, which ignores the program counter.
impl PartialEq for Item {
    fn eq(&self, other: &Self) -> bool {
        self.has_hash_of(other)
            && injection::is_same(&self.injection, &other.injection)
            && self.field_loaded_from_register == other.field_loaded_from_register
            && self.user_value == other.user_value
    }
}

impl Item {
    /// Whether everything is equal that is part of the hash code.
    pub fn has_hash_of(&self, other: &Self) -> bool {
        self.signature == other.signature
            && self.constant == other.constant
            && self.source == other.source
            && self.special_kind == other.special_kind
            && self.register == other.register
            && self.is_initial_parameter == other.is_initial_parameter
            && self.is_null == other.is_null
            && self.could_be_zero_flag == other.could_be_zero_flag
    }

    /// `new Item(signature)`
    pub fn new(signature: &str) -> Self {
        let special_kind = kind_from_signature(signature).unwrap_or_default();
        Self {
            special_kind,
            signature: signature.into(),
            constant: None,
            source: None,
            pc: -1,
            register: -1,
            field_loaded_from_register: -1,
            injection: None,
            user_value: None,
            is_initial_parameter: false,
            is_null: false,
            could_be_zero_flag: false,
        }
    }

    /// `new Item()`: a null reference.
    pub fn null() -> Self {
        Self::null_of("Ljava/lang/Object;")
    }

    pub fn null_of(signature: &str) -> Self {
        Self { is_null: true, ..Self::new(signature) }
    }

    pub fn with_constant(signature: &str, constant: Option<Constant>) -> Self {
        let mut item = Self::new(signature);
        let integer = match constant {
            Some(Constant::Int(v)) => Some(i64::from(v)),
            Some(Constant::Long(v)) => Some(v),
            _ => None,
        };
        match integer {
            Some(0) => item.could_be_zero_flag = true,
            Some(v) if v & 0xff == 0 => item.special_kind = SpecialKind::Low8BitsClear,
            _ => {}
        }
        item.constant = constant;
        item
    }

    pub fn int(value: i32) -> Self {
        Self::with_constant("I", Some(Constant::Int(value)))
    }

    pub fn long(value: i64) -> Self {
        Self::with_constant("J", Some(Constant::Long(value)))
    }

    pub fn float(value: f32) -> Self {
        Self::with_constant("F", Some(Constant::Float(value)))
    }

    pub fn double(value: f64) -> Self {
        Self::with_constant("D", Some(Constant::Double(value)))
    }

    pub fn into_ref(self) -> ItemRef {
        Rc::new(RefCell::new(self))
    }

    pub fn of_kind(self, special_kind: SpecialKind) -> Self {
        Self { special_kind, ..self }
    }

    pub fn at_pc(self, pc: i32) -> Self {
        Self { pc, ..self }
    }

    pub fn initial_argument(signature: &str, register: i32) -> Self {
        Self { is_initial_parameter: true, register, ..Self::new(signature) }
    }

    pub fn type_only(signature: &str) -> Self {
        Self { special_kind: SpecialKind::TypeOnly, ..Self::new(signature) }
    }

    /// `new Item(signature, field, register)`, which leaves the kind of bytes and characters unset.
    pub fn loaded_field(signature: &str, field: Rc<MemberId>, register: i32) -> Self {
        Self {
            special_kind: SpecialKind::NotSpecial,
            source: Some(Source::Field(field)),
            field_loaded_from_register: register,
            ..Self::new(signature)
        }
    }

    /// `new Item(item, signature)`
    pub fn cast(&self, signature: &str) -> Self {
        let mut item = self.clone();
        item.signature = signature.into();
        item.constant = item.constant.map(|constant| constant.cast(signature));
        if !signature.starts_with(['L', '[']) {
            item.source = None;
        }
        item.special_kind = kind_from_signature(signature).unwrap_or(item.special_kind);
        item
    }

    /// Long or double.
    pub fn is_wide(&self) -> bool {
        matches!(&*self.signature, "J" | "D")
    }

    pub fn size(&self) -> i32 {
        if self.is_wide() { 2 } else { 1 }
    }

    pub fn set_could_be_zero(&mut self, could_be_zero: bool) {
        self.could_be_zero_flag = could_be_zero;
    }

    pub fn could_be_zero(&self) -> bool {
        self.could_be_zero_flag || self.is_zero()
    }

    pub fn is_zero(&self) -> bool {
        self.constant == Some(Constant::Int(0))
    }

    pub fn set_loaded_from_field(&mut self, field: Option<Rc<MemberId>>, register: i32) {
        self.source = field.map(Source::Field);
        self.field_loaded_from_register = register;
        self.register = -1;
    }

    pub fn field(&self) -> Option<&MemberId> {
        match &self.source {
            Some(Source::Field(field)) => Some(field),
            _ => None,
        }
    }

    pub fn returned_by(&self) -> Option<&MemberId> {
        match &self.source {
            Some(Source::Method(method)) => Some(method),
            _ => None,
        }
    }

    /// `sameValue`: certainly the same value, not just one of the same kind.
    pub fn is_same_value(&self, other: &Self) -> bool {
        self == other && (self.register != -1 || self.field_loaded_from_register != -1)
    }

    pub fn is_tainted(&self) -> bool {
        self.special_kind == SpecialKind::ServletRequestTainted
    }

    pub fn is_newly_allocated(&self) -> bool {
        self.special_kind == SpecialKind::NewlyAllocated
    }

    pub fn has_int_constant(&self, value: i32) -> bool {
        self.constant.as_ref().and_then(Constant::number_as_int) == Some(value)
    }

    pub fn is_non_negative(&self) -> bool {
        self.special_kind == SpecialKind::NonNegative
            || self.constant.as_ref().and_then(Constant::number_as_double).is_some_and(|v| v >= 0.0)
    }

    pub fn value_could_be_negative(&self) -> bool {
        use SpecialKind::*;
        !self.is_non_negative()
            && matches!(
                self.special_kind,
                RandomInt
                    | SignedByte
                    | HashcodeInt
                    | RandomIntRemainder
                    | HashcodeIntRemainder
                    | MathAbsOfRandom
                    | MathAbsOfHashcode
            )
    }

    pub fn might_rarely_be_negative(&self) -> bool {
        use SpecialKind::*;
        !self.is_non_negative() && matches!(self.special_kind, MathAbsOfRandom | MathAbsOfHashcode)
    }

    /// `checkForIntegerMinValue`: a random or hash value that may be `Integer.MIN_VALUE`.
    pub fn may_be_min_value(&self) -> bool {
        use SpecialKind::*;
        !self.is_non_negative() && matches!(self.special_kind, RandomInt | HashcodeInt)
    }

    pub fn is_servlet_writer(&self) -> bool {
        const OUTPUT_STREAMS: [&str; 2] =
            ["Ljavax/servlet/ServletOutputStream;", "Ljakarta/servlet/ServletOutputStream;"];
        const RESPONSES: [&str; 2] = [
            "javax/servlet/http/HttpServletResponse",
            "jakarta/servlet/http/HttpServletResponse",
        ];
        self.special_kind == SpecialKind::ServletOutput
            || OUTPUT_STREAMS.contains(&&*self.signature)
            || self.returned_by().is_some_and(|method| {
                RESPONSES.contains(&method.class.as_str())
                    && matches!(method.name.as_str(), "getWriter" | "getOutputStream")
            })
    }

    pub fn clear_newly_allocated(&mut self) {
        if self.is_newly_allocated() {
            if self.signature.starts_with("Ljava/lang/StringB") {
                self.constant = None;
            }
            self.special_kind = SpecialKind::NotSpecial;
        }
    }

    /// Forgets everything that only makes sense within one method.
    pub fn make_cross_method(&mut self) {
        self.pc = -1;
        self.register = -1;
        self.field_loaded_from_register = -1;
    }
}

fn kind_from_signature(signature: &str) -> Option<SpecialKind> {
    match signature {
        "B" => Some(SpecialKind::SignedByte),
        "C" => Some(SpecialKind::NonNegative),
        _ => None,
    }
}
