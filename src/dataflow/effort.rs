//! The levels of `-effort`, as the tables of analysis features in `FindBugs`.

/// `more` is the same as the default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Effort {
    Min,
    Less,
    Default,
    Max,
}

impl Effort {
    pub fn by_name(name: &str) -> Option<Self> {
        Some(match name {
            "min" => Self::Min,
            "less" => Self::Less,
            "default" | "more" => Self::Default,
            "max" => Self::Max,
            _ => return None,
        })
    }

    /// `ACCURATE_EXCEPTIONS`, `MODEL_INSTANCEOF` and not `CONSERVE_SPACE`.
    pub fn is_accurate(self) -> bool {
        self > Self::Min
    }

    pub fn skips_huge_methods(self) -> bool {
        self < Self::Max
    }

    /// `INTERPROCEDURAL_ANALYSIS` and the two features of the null pointer analysis.
    pub fn is_interprocedural(self) -> bool {
        self >= Self::Default
    }

    pub fn includes_referenced_classes(self) -> bool {
        self == Self::Max
    }
}
