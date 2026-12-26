//! The nodes of a compiled pattern.

use std::rc::Rc;

/// `CharPredicate`, which is asked about code points.
pub type CharSet = Rc<dyn Fn(u32) -> bool>;

/// Which differences between upper and lower case do not matter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Case {
    Exact,
    Ascii,
    Unicode,
}

/// `Qtype`
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Greedy,
    Lazy,
    Possessive,
}

pub enum Node {
    /// `CharProperty`
    Character(CharSet),
    /// Characters after `Case::fold`.
    Slice(Vec<u32>, Case),
    LineEnding,
    /// `NFCCharProperty` and `XGrapheme`, which cannot be matched.
    Varying,
    /// `BackRef` and `CIBackRef`
    BackReference(usize, Case),
    /// `CharPropertyGreedy`
    Greedy { set: CharSet, min: i32 },
    /// `Ques`
    Optional { body: Vec<Node>, mode: Mode },
    /// `Ques` with `INDEPENDENT`
    Independent(Vec<Node>),
    /// `Curly` and `GroupCurly`. The original does not go back into the body once it matched.
    Repeated(Repeated),
    Branch(Vec<Vec<Node>>),
    Loop(Loop),
    /// `GroupHead` and `GroupTail` of a capturing group.
    Open(usize),
    Close(usize),
    Still(Still),
}

impl Node {
    /// `newSlice`
    pub fn slice(text: Vec<u32>, case: Case) -> Self {
        Self::Slice(text.into_iter().map(|ch| case.fold(ch)).collect(), case)
    }
}

pub struct Repeated {
    pub body: Vec<Node>,
    pub min: i32,
    pub max: i32,
    pub mode: Mode,
    /// The group that every round captures.
    pub group: Option<usize>,
}

/// `Loop` and `LazyLoop`
pub struct Loop {
    pub body: Vec<Node>,
    pub min: i32,
    pub max: i32,
    pub is_lazy: bool,
    /// Tells loops apart.
    pub id: usize,
}

/// Matches nothing, but looks at what is around.
pub enum Still {
    Begin,
    End,
    Caret { is_unix: bool },
    Dollar { is_unix: bool, is_multiline: bool },
    LastMatch,
    /// `Bound`: whether there is a boundary of a word.
    WordBoundary { is_wanted: bool, is_unicode: bool },
    /// `GraphemeBound`, which cannot be matched.
    GraphemeBoundary,
    /// `Pos` and `Neg`
    Ahead { body: Vec<Node>, is_wanted: bool },
    /// `Behind` and `NotBehind`
    Behind { body: Vec<Node>, longest: i32, is_wanted: bool },
}
