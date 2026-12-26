//! Port of `IsNullValue`.

use std::fmt;

use crate::cfg::Location;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Null,
    CheckedNull,
    NonNull,
    CheckedNonNull,
    /// It was used in a way that would have failed if it were null.
    Used,
    NullOnSomePath,
    Unknown,
    NullOnComplexPath,
}

/// What is known about a value being null, and where that comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NullValue {
    kind: Kind,
    flags: u8,
    /// For `Kind::Used`.
    used_at: Option<Location>,
}

impl NullValue {
    pub const NULL: Self = Self::plain(Kind::Null);
    pub const CHECKED_NULL: Self = Self::plain(Kind::CheckedNull);
    pub const NON_NULL: Self = Self::plain(Kind::NonNull);
    pub const CHECKED_NON_NULL: Self = Self::plain(Kind::CheckedNonNull);
    pub const NULL_ON_SOME_PATH: Self = Self::plain(Kind::NullOnSomePath);
    pub const UNKNOWN: Self = Self::plain(Kind::Unknown);
    pub const NULL_ON_COMPLEX_PATH: Self = Self::plain(Kind::NullOnComplexPath);

    const EXCEPTION: u8 = 1;
    pub const PARAMETER: u8 = 2;
    pub const RETURNED: u8 = 4;
    pub const FIELD: u8 = 8;
    pub const READ_LINE: u8 = 16 | Self::RETURNED;
    pub const CHECK_FOR_NULL: u8 = 32 | Self::RETURNED;

    const fn plain(kind: Kind) -> Self {
        Self { kind, flags: 0, used_at: None }
    }

    /// `noKaboomNonNullValue`
    pub fn used_at(location: Location) -> Self {
        Self { used_at: Some(location), ..Self::plain(Kind::Used) }
    }

    pub fn with_flags(self, flags: u8) -> Self {
        Self { flags: self.flags | flags, ..self }
    }

    pub fn has_flags(self, flags: u8) -> bool {
        self.flags & flags == flags
    }

    pub fn on_exception_path(self) -> Self {
        self.with_flags(Self::EXCEPTION)
    }

    pub fn is_on_exception_path(self) -> bool {
        self.has_flags(Self::EXCEPTION)
    }

    pub fn is_null(self) -> bool {
        matches!(self.kind, Kind::Null | Kind::CheckedNull)
    }

    pub fn is_non_null(self) -> bool {
        matches!(self.kind, Kind::NonNull | Kind::CheckedNonNull | Kind::Used)
    }

    pub fn is_null_on_some_path(self) -> bool {
        self.kind == Kind::NullOnSomePath
    }

    /// `isDefinitelyNull` or `isNullOnSomePath`
    pub fn might_be_null(self) -> bool {
        self.is_null() || self.is_null_on_some_path()
    }

    pub fn is_null_on_complex_path(self) -> bool {
        self.kind == Kind::NullOnComplexPath
    }

    pub fn is_checked(self) -> bool {
        matches!(self.kind, Kind::CheckedNull | Kind::CheckedNonNull)
    }

    pub fn was_used(self) -> bool {
        self.kind == Kind::Used
    }

    /// `getLocationOfKaBoom`
    pub fn use_location(self) -> Option<Location> {
        self.used_at
    }

    pub fn after_split(self) -> Self {
        if self.is_null_on_some_path() { Self::NULL_ON_COMPLEX_PATH } else { self }
    }

    pub fn merge(self, other: Self) -> Self {
        if self == other {
            return self;
        }
        let mut flags = self.flags & other.flags;
        if !self.might_be_null() && other.is_on_exception_path()
            || !other.might_be_null() && self.is_on_exception_path()
        {
            flags |= Self::EXCEPTION;
        }
        match merged_kind(self.kind.min(other.kind), self.kind.max(other.kind)) {
            Kind::Used => Self { used_at: self.used_at, ..Self::plain(Kind::Used) },
            kind => Self { flags, ..Self::plain(kind) },
        }
    }
}

fn merged_kind(low: Kind, high: Kind) -> Kind {
    use Kind::*;
    match (low, high) {
        (Null, Null | CheckedNull) => Null,
        (CheckedNull, CheckedNull) => CheckedNull,
        (Null | CheckedNull, _) | (_, NullOnSomePath) | (NullOnSomePath, _) => NullOnSomePath,
        (CheckedNonNull, CheckedNonNull) => CheckedNonNull,
        (Used, Used) => Used,
        (_, NullOnComplexPath) => NullOnComplexPath,
        (_, Unknown) => Unknown,
        _ => NonNull,
    }
}

/// `IsNullValue.toString` without the comma at its end.
impl fmt::Display for NullValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self.kind {
            Kind::Null => "n",
            Kind::CheckedNull => "w",
            Kind::NonNull => "N",
            Kind::CheckedNonNull => "W",
            Kind::Used => "K",
            Kind::NullOnSomePath => "s",
            Kind::Unknown => "-",
            Kind::NullOnComplexPath => "/",
        })
    }
}
