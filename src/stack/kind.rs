//! The `SpecialKind`s of `OpcodeStack.Item`.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SpecialKind {
    #[default]
    NotSpecial,
    SignedByte,
    RandomInt,
    Low8BitsClear,
    HashcodeInt,
    IntegerSum,
    AverageComputedUsingDivision,
    FloatMath,
    RandomIntRemainder,
    HashcodeIntRemainder,
    FileSeparatorString,
    MathAbs,
    MathAbsOfRandom,
    MathAbsOfHashcode,
    NonNegative,
    NastyFloatMath,
    FileOpenedInAppendMode,
    ServletRequestTainted,
    NewlyAllocated,
    ZeroMeansNull,
    NonzeroMeansNull,
    ResultOfI2L,
    ResultOfL2I,
    ServletOutput,
    TypeOnly,
}

impl SpecialKind {
    pub fn of_abs(self) -> Self {
        match self {
            Self::HashcodeInt => Self::MathAbsOfHashcode,
            Self::RandomInt => Self::MathAbsOfRandom,
            _ => Self::MathAbs,
        }
    }

    pub fn of_remainder(self) -> Self {
        match self {
            Self::HashcodeInt => Self::HashcodeIntRemainder,
            Self::RandomInt => Self::RandomIntRemainder,
            _ => Self::NotSpecial,
        }
    }

    /// The name in `Item.toString`.
    pub fn label(self) -> Option<&'static str> {
        Some(match self {
            Self::NotSpecial => return None,
            Self::SignedByte => "signed_byte",
            Self::RandomInt => "random_int",
            Self::Low8BitsClear => "low8clear",
            Self::HashcodeInt => "hashcode_int",
            Self::IntegerSum => "int_sum",
            Self::AverageComputedUsingDivision => "averageComputingUsingDivision",
            Self::FloatMath => "floatMath",
            Self::RandomIntRemainder => "random_int_rem",
            Self::HashcodeIntRemainder => "hashcode_int_rem",
            Self::FileSeparatorString => "file_separator_string",
            Self::MathAbs => "Math.abs",
            Self::MathAbsOfRandom => "abs_of_random",
            Self::MathAbsOfHashcode => "abs_of_hashcode",
            Self::NonNegative => "non_negative",
            Self::NastyFloatMath => "nastyFloatMath",
            Self::FileOpenedInAppendMode => "file opened in append mode",
            Self::ServletRequestTainted => "servlet request tainted",
            Self::NewlyAllocated => "new",
            Self::ZeroMeansNull => "zero means null",
            Self::NonzeroMeansNull => "nonzero means null",
            Self::ResultOfI2L => "#21(null)",
            Self::ResultOfL2I => "#22(null)",
            Self::ServletOutput => "servlet_output",
            Self::TypeOnly => "type_only",
        })
    }
}
