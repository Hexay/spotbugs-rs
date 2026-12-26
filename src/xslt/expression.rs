//! The syntax tree of an XPath expression.

#[derive(Debug, Clone)]
pub enum Expr {
    Text(String),
    Integer(i64),
    Decimal(f64),
    Variable(String),
    Context,
    /// `None` is the empty sequence.
    Sequence(Vec<Expr>),
    If(Box<Expr>, Box<Expr>, Box<Expr>),
    Or(Box<Expr>, Box<Expr>),
    And(Box<Expr>, Box<Expr>),
    /// A general comparison: one of `=`, `!=`, `<`, `<=`, `>` and `>=`.
    Compare(&'static str, Box<Expr>, Box<Expr>),
    /// One of `+`, `-`, `*`, `div` and `mod`.
    Arithmetic(&'static str, Box<Expr>, Box<Expr>),
    Call(String, Vec<Expr>),
    /// The document that the context node is in.
    Root,
    /// A step for each node that the first expression finds.
    Path(Box<Expr>, Box<Expr>),
    Step(Axis, NodeTest, Vec<Expr>),
    Filter(Box<Expr>, Vec<Expr>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Axis {
    Child,
    Attribute,
    Parent,
    DescendantOrSelf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NodeTest {
    Name(String),
    AnyName,
    AnyText,
    AnyNode,
}
